<script lang="ts">
  import type { Snippet } from "svelte";
  import {
    Archive,
    AtSign,
    Ban,
    CheckCheck,
    ChevronDown,
    ChevronRight,
    Ellipsis,
    FolderInput,
    Globe,
    HardDriveDownload,
    Inbox,
    ListFilter,
    ListTree,
    LoaderCircle,
    Mail,
    MailOpen,
    Paperclip,
    PenLine,
    RefreshCw,
    Reply,
    Search,
    Signature,
    SlidersHorizontal,
    Star,
    Trash2,
    X,
  } from "@lucide/svelte";
  import { t, tk } from "../i18n.svelte";
  import type { MailFilter, MailFolder, MailSummary } from "../api";
  import { folderName, unseenOf } from "./folders";
  import { when, who } from "./format";
  import HistoryMode from "../HistoryMode.svelte";
  import HistoryRow from "../HistoryRow.svelte";
  let fullHistory = $state(false);
  import type { MailThread } from "./threads";

  let {
    folders,
    folder,
    current,
    messages,
    hidden = 0,
    total,
    selected,
    loading,
    error,
    more,
    moreError,
    searching,
    filter,
    hasArchive,
    hasJunk,
    permanent,
    confirmDelete,
    wholeThread = false,
    query = $bindable(),
    picked = $bindable(),
    searchInput = $bindable(),
    advanced = $bindable(false),
    searchPanel,
    snoozedPanel,
    oncompose,
    onsignature,
    onaliases,
    onrules,
    onsite,
    onchoosefolder,
    onfoldermenu,
    onsearch,
    onclearsearch,
    onmarkallread,
    onrefresh,
    onchoosefilter,
    onmove,
    onremove,
    onchoosemove,
    onmarkpicked,
    onkeydown,
    onretry,
    onloadmore,
    ondragstart,
    ondragend,
    onclickitem,
    ontoggleflag,
    threads = null,
    expanded = () => false,
    threadOn = null,
    grouping = false,
    account,
    accountUnread = 0,
    onclickthread = () => {},
    onpopitem = () => {},
    ontogglethreads = () => {},
    offline = false,
    stored = () => false,
    children,
  }: {
    folders: MailFolder[];
    /** Caminho da pasta aberta. */
    folder: string;
    current: MailFolder | undefined;
    messages: MailSummary[];
    /** Carregadas que não estão à vista (adiadas, spec 68). */
    hidden?: number;
    total: number;
    selected: number | null;
    loading: boolean;
    error: string;
    /** Buscando a próxima leva da rolagem infinita (spec 27). */
    more: boolean;
    moreError: string;
    /** Há busca por texto ou filtros da pesquisa valendo. */
    searching: boolean;
    /** Painel dos filtros da pesquisa (spec 66). */
    advanced?: boolean;
    searchPanel?: Snippet;
    /** Adiados, no topo da lista (spec 68). */
    snoozedPanel?: Snippet;
    filter: MailFilter;
    hasArchive: boolean;
    hasJunk: boolean;
    permanent: boolean;
    confirmDelete: boolean;
    /** As escolhidas são exatamente uma conversa (o aviso diz "a conversa"). */
    wholeThread?: boolean;
    query: string;
    /** Seleção com Cmd/Ctrl ou Shift (spec 28). */
    picked: number[];
    searchInput: HTMLInputElement | undefined;
    oncompose: () => void;
    onsignature: () => void;
    onaliases: () => void;
    onrules: () => void;
    onsite: () => void;
    onchoosefolder: (path: string) => void;
    /** Menu da pasta aberta (spec 73); ausente: sem rede. */
    onfoldermenu?: (at: { x: number; y: number }) => void;
    onsearch: (e: SubmitEvent) => void;
    onclearsearch: () => void;
    onmarkallread: () => void;
    onrefresh: () => void;
    onchoosefilter: (next: MailFilter) => void;
    /** Move as escolhidas para o papel `target` (`role:…`). */
    onmove: (target: string, done: string) => void;
    onremove: () => void;
    onchoosemove: (e: MouseEvent) => void;
    onmarkpicked: (flag: "seen" | "flagged", on: boolean) => void;
    onkeydown: (e: KeyboardEvent) => void;
    onretry: () => void;
    onloadmore: () => void;
    ondragstart: (e: DragEvent, uid: number) => void;
    ondragend: () => void;
    onclickitem: (e: MouseEvent, uid: number) => void;
    ontoggleflag: (m: MailSummary) => void;
    /** Conversas (spec 40): `null` mostra a lista plana. */
    threads?: MailThread[] | null;
    expanded?: (t: MailThread) => boolean;
    /** Conversa escolhida (as ações valem para todas as mensagens dela). */
    threadOn?: string | null;
    /** "Agrupar em conversas" ligado. */
    grouping?: boolean;
    /** Contador da conta, para a Caixa de Entrada antes da primeira rodada. */
    accountUnread?: number;
    /** Endereço da única conta que receberá as ações da seleção. */
    account: string;
    onclickthread?: (e: MouseEvent, t: MailThread) => void;
    /** Dois cliques numa mensagem: abre em outra janela (spec 55, R1). */
    onpopitem?: (e: MouseEvent, uid: number) => void;
    ontogglethreads?: () => void;
    /** Sem conexão (spec 42): ações que mudam o servidor desabilitadas (R13)
     * e o aviso no lugar do erro (R9). */
    offline?: boolean;
    /** A mensagem abre sem rede (cópia guardada, R9). */
    stored?: (uid: number) => boolean;
    /** Abas dos editores abertos (embaixo da lista, em janela estreita). */
    children?: Snippet;
  } = $props();

  /** Avisa quando o fim da lista chega perto da área visível. */
  function nearEnd(node: HTMLElement) {
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) onloadmore();
      },
      { root: node.closest(".items"), rootMargin: "0px 0px 600px 0px" },
    );
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  const why = $derived(t("Sem conexão com o servidor."));
  /** Dica: a razão quando desabilitado sem rede. */
  const tip = (label: string) => (offline ? `${label} — ${why}` : label);
</script>

<section class="list" aria-label={t("Mensagens")}>
  <div class="narrow-bar">
    <select value={folder} onchange={(e) => onchoosefolder(e.currentTarget.value)} aria-label={t("Pasta")}>
      {#each folders as f (f.path)}
        {@const n = unseenOf(f, accountUnread)}
        <option value={f.path}>{"  ".repeat(Math.min(f.depth, 4))}{folderName(f)}{n ? ` (${n})` : ""}</option>
      {/each}
    </select>
    <button class="icon-btn" disabled={!onfoldermenu} aria-haspopup="menu" aria-label={t("Opções da pasta")} title={t("Opções da pasta")}
      onclick={(e) => {
        const r = e.currentTarget.getBoundingClientRect();
        onfoldermenu?.({ x: r.left, y: r.bottom + 4 });
      }}><Ellipsis size={15} /></button>
    <button class="icon-btn" onclick={() => oncompose()} aria-label={t("Escrever")} title={t("Escrever")}><PenLine size={15} /></button>
    <button class="icon-btn" onclick={onsignature} aria-label={t("Assinatura")} title={t("Assinatura")}><Signature size={15} /></button>
    <button class="icon-btn" onclick={onaliases} aria-label={t("Meus endereços")} title={t("Meus endereços")}><AtSign size={15} /></button>
    <button class="icon-btn" onclick={onrules} aria-label={t("Regras")} title={t("Regras")}><ListFilter size={15} /></button>
    <button class="icon-btn" onclick={onsite} aria-label={t("Abrir no site")} title={t("Abrir no site")}><Globe size={15} /></button>
  </div>
  <form class="search" onsubmit={onsearch} role="search">
    <Search size={15} />
    <input bind:this={searchInput} bind:value={query} placeholder={t("Buscar em {nome}", { nome: current ? folderName(current) : t("e-mails") })} aria-label={t("Buscar e-mails")} />
    {#if searching}
      <button type="button" class="icon-btn ghost" onclick={onclearsearch} aria-label={t("Limpar a busca")}><X size={14} /></button>
    {/if}
    <button
      type="button"
      class="icon-btn ghost"
      class:active={advanced}
      onclick={() => (advanced = !advanced)}
      aria-expanded={advanced}
      aria-label={t("Filtros da busca")}
      title={t("Filtros da busca")}
    >
      <SlidersHorizontal size={15} />
    </button>
    {#if !searching && filter === "all"}
      <button type="button" class="icon-btn ghost" disabled={offline} onclick={onmarkallread} aria-label={t("Marcar todas como lidas")} title={tip(t("Marcar todas como lidas"))}>
        <CheckCheck size={15} />
      </button>
    {/if}
    <button
      type="button"
      class="icon-btn ghost"
      class:active={grouping}
      onclick={ontogglethreads}
      aria-pressed={grouping}
      aria-label={grouping ? t("Desagrupar conversas") : t("Agrupar em conversas")}
      title={grouping ? t("Desagrupar conversas") : t("Agrupar em conversas")}
    >
      <ListTree size={15} />
    </button>
    <button type="button" class="icon-btn ghost" onclick={onrefresh} aria-label={t("Atualizar")} title={t("Atualizar")}>
      <RefreshCw size={15} class={loading ? "spin" : ""} />
    </button>
  </form>
  {#if advanced}{@render searchPanel?.()}{/if}
  <div class="filters" role="group" aria-label={t("Filtrar")}>
    {#each [["all", tk("Todas")], ["unread", tk("Não lidas")], ["flagged", tk("Com estrela")], ["attachments", tk("Com anexo")]] as [value, label] (value)}
      <button class="chip" class:on={filter === value} aria-pressed={filter === value} onclick={() => onchoosefilter(value as MailFilter)}>{t(label)}</button>
    {/each}
  </div>
  {#if picked.length}
    <div class="bulk" role="toolbar" aria-label={t("Selecionadas")}>
      <button class="icon-btn ghost" onclick={() => (picked = [])} aria-label={t("Cancelar a seleção")} title={t("Cancelar a seleção")}><X size={15} /></button>
      <span class="count">{t("{n} selecionadas", { n: picked.length })} · <bdi>{account}</bdi></span>
      {#if hasArchive && current?.role !== "archive" && current?.role !== "all"}
        <button class="icon-btn" disabled={offline} onclick={() => onmove("role:archive", t("{n} arquivadas.", { n: picked.length }))} title={tip(t("Arquivar"))} aria-label={t("Arquivar")}><Archive size={15} /></button>
      {/if}
      {#if current?.role === "junk"}
        <button class="icon-btn" disabled={offline} onclick={() => onmove("role:inbox", t("Movidas para a Caixa de Entrada."))} title={tip(t("Não é spam"))} aria-label={t("Não é spam")}><Inbox size={15} /></button>
      {:else if hasJunk}
        <button class="icon-btn" disabled={offline} onclick={() => onmove("role:junk", t("Movidas para o Spam."))} title={tip(t("Spam"))} aria-label={t("Marcar como spam")}><Ban size={15} /></button>
      {/if}
      <button class="icon-btn" class:danger={confirmDelete} disabled={offline} onclick={() => onremove()} title={tip(permanent ? t("Excluir de vez") : t("Excluir"))} aria-label={permanent ? t("Excluir de vez") : t("Excluir")}><Trash2 size={15} /></button>
      <button class="icon-btn" disabled={offline} onclick={(e) => onchoosemove(e)} title={tip(t("Mover para…"))} aria-label={t("Mover para…")}><FolderInput size={15} /></button>
      <button class="icon-btn" disabled={offline} onclick={() => onmarkpicked("seen", true)} title={tip(t("Marcar como lidas"))} aria-label={t("Marcar como lidas")}><MailOpen size={15} /></button>
      <button class="icon-btn" disabled={offline} onclick={() => onmarkpicked("seen", false)} title={tip(t("Marcar como não lidas"))} aria-label={t("Marcar como não lidas")}><Mail size={15} /></button>
      <button class="icon-btn" disabled={offline} onclick={() => onmarkpicked("flagged", true)} title={tip(t("Marcar com estrela"))} aria-label={t("Marcar com estrela")}><Star size={15} /></button>
      {#if confirmDelete}<span class="confirm">{permanent ? t("Clique de novo para excluir de vez") : wholeThread ? t("Clique de novo para excluir a conversa inteira") : t("Clique de novo para excluir as {n} mensagens", { n: picked.length })}</span>{/if}
    </div>
  {/if}
  {#if messages.length > 150}<HistoryMode bind:full={fullHistory} />{/if}
  {@render snoozedPanel?.()}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <ul class="items" tabindex="0" {onkeydown} aria-busy={loading}>
    {#if error}
      <li class="empty error" class:offline role="alert">
        {offline ? t("Sem conexão. A lista guardada continua à vista; o ícone marca as que abrem sem rede.") : error}
        <button class="btn" onclick={() => onretry()}>{t("Tentar de novo")}</button>
      </li>
    {:else if !messages.length && !loading && !total}
      <li class="empty">{searching ? t("Nada encontrado.") : t("Nenhuma mensagem.")}</li>
    {/if}
    {#snippet row(m: MailSummary, nested: boolean)}
      <li class:nested>
        <HistoryRow enabled={messages.length > 150 && !fullHistory} keep={m.uid === selected}>
        <button
          class="item"
          class:unread={!m.seen}
          class:on={m.uid === selected || picked.includes(m.uid)}
          class:picked={picked.includes(m.uid)}
          draggable={!offline}
          ondragstart={(e) => ondragstart(e, m.uid)}
          {ondragend}
          onclick={(e) => onclickitem(e, m.uid)}
          ondblclick={(e) => onpopitem(e, m.uid)}
        >
          <span class="line">
            <span class="who">{current?.role === "sent" || current?.role === "drafts" ? t("Para: {valor}", { valor: who(m.to[0]) }) : who(m.from)}</span>
            {#if m.hasAttachments}<Paperclip size={12} />{/if}
            {#if m.answered}<Reply size={12} />{/if}
            {#if offline && stored(m.uid)}<span class="stored" title={t("Abre sem rede")} aria-label={t("Abre sem rede")}><HardDriveDownload size={12} /></span>{/if}
            <span class="date">{when(m.date)}</span>
          </span>
          <span class="subject">{m.subject || t("(sem assunto)")}</span>
          <span class="preview">{m.preview}</span>
        </button>
        <button
          class="star"
          class:on={m.flagged}
          disabled={offline}
          title={offline ? why : undefined}
          onclick={() => ontoggleflag(m)}
          aria-label={m.flagged ? t("Tirar a estrela") : t("Marcar com estrela")}
          aria-pressed={m.flagged}
        >
          <Star size={14} />
        </button>
        </HistoryRow>
      </li>
    {/snippet}
    {#if threads}
      {#each threads as th (th.key)}
        {#if th.messages.length === 1}
          {@render row(th.latest, false)}
        {:else}
          {@const open = expanded(th)}
          {@const m = th.latest}
          <li class="thread" class:open>
            <button
              class="item"
              class:unread={th.unread}
              class:on={threadOn === th.key}
              class:picked={threadOn === th.key}
              aria-expanded={open}
              draggable="true"
              ondragstart={(e) => ondragstart(e, m.uid)}
              {ondragend}
              onclick={(e) => onclickthread(e, th)}
              title={t("Conversa com {n} mensagens", { n: th.messages.length })}
            >
              <span class="line">
                {#if open}<ChevronDown size={13} />{:else}<ChevronRight size={13} />{/if}
                <span class="who">{current?.role === "sent" || current?.role === "drafts" ? t("Para: {valor}", { valor: who(m.to[0]) }) : who(m.from)}</span>
                <span class="n" aria-label={t("{n} mensagens", { n: th.messages.length })}>{th.messages.length}</span>
                {#if th.attachments}<Paperclip size={12} />{/if}
                <span class="date">{when(m.date)}</span>
              </span>
              <span class="subject">{m.subject || t("(sem assunto)")}</span>
              <span class="preview">{m.preview}</span>
            </button>
            {#if th.flagged}<span class="star on static" aria-hidden="true"><Star size={14} /></span>{/if}
          </li>
          {#if open}
            {#each th.messages as c (c.uid)}{@render row(c, true)}{/each}
            {#if messages.length < total}
              <li class="nested hint">{t("Mais mensagens desta conversa podem aparecer ao rolar a lista.")}</li>
            {/if}
          {/if}
        {/if}
      {/each}
    {:else}
      {#each messages as m (m.uid)}{@render row(m, false)}{/each}
    {/if}
    {#if messages.length < total && !error}
      {#if moreError}
        <li class="more error" role="alert">
          {moreError}
          <button class="btn" onclick={() => onloadmore()}>{t("Tentar de novo")}</button>
        </li>
      {:else}
        <!-- Nova a cada leva: o observador avisa de novo se o fim continuar à vista. -->
        {#key `${messages.length + hidden}-${loading}`}
          <li class="more" use:nearEnd aria-hidden={!more}>
            {#if more}<LoaderCircle size={15} class="spin" /> {t("Carregando mais…")}{/if}
          </li>
        {/key}
      {/if}
    {/if}
  </ul>
  {@render children?.()}
</section>

<style>
  .list {
    display: flex;
    flex-direction: column;
    border-right: 1px solid var(--border);
    min-height: 0;
    min-width: 0;
  }
  .narrow-bar {
    display: none;
    gap: 6px;
    padding: 8px 8px 0;
  }
  .narrow-bar select {
    flex: 1;
    min-width: 0;
    padding: 5px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 8px 8px 12px;
    border-bottom: 1px solid var(--border);
    color: var(--text-muted);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
    font: inherit;
    padding: 4px 0;
  }
  .items {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    flex: 1;
    outline: none;
  }
  .items li {
    position: relative;
    border-bottom: 1px solid var(--border);
  }
  .item {
    content-visibility: auto;
    contain-intrinsic-block-size: auto 58px;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 9px 34px 9px 14px;
    border: 0;
    background: transparent;
    color: var(--text);
    text-align: left;
    cursor: pointer;
    font: inherit;
  }
  .item:hover {
    background: var(--bg-hover);
  }
  .item.on {
    background: var(--bg-hover);
    box-shadow: inset 3px 0 0 var(--primary);
  }
  .line {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-muted);
  }
  .who {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13.5px;
    color: var(--text);
  }
  .date {
    font-size: 12px;
    color: var(--text-faint);
    white-space: nowrap;
  }
  .subject,
  .preview {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
  }
  .preview {
    color: var(--text-faint);
    font-size: 12.5px;
  }
  .unread .who,
  .unread .subject {
    font-weight: 650;
  }
  .unread .who::before {
    content: "";
    display: inline-block;
    width: 7px;
    height: 7px;
    margin-right: 6px;
    border-radius: 50%;
    background: var(--primary);
    vertical-align: 1px;
  }
  .star {
    position: absolute;
    right: 8px;
    bottom: 8px;
    border: 0;
    background: transparent;
    color: var(--text-faint);
    padding: 3px;
    cursor: pointer;
    opacity: 0;
  }
  .items li:hover .star,
  .star:focus-visible,
  .star.on {
    opacity: 1;
  }
  .star.on {
    color: #e3a008;
  }
  .star.on :global(svg) {
    fill: currentColor;
  }
  .empty {
    padding: 24px 16px;
    color: var(--text-muted);
    font-size: 13px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
  }
  .error {
    color: var(--danger);
  }
  .error.offline {
    color: var(--warn-text);
    background: var(--warn-bg);
  }
  .stored {
    display: inline-flex;
    color: var(--text-muted);
  }
  .filters {
    display: flex;
    gap: 4px;
    padding: 0 10px 8px;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .chip {
    flex-shrink: 0;
    padding: 3px 10px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: transparent;
    font: inherit;
    font-size: 12px;
    color: var(--text-muted);
    cursor: pointer;
  }
  .chip:hover {
    background: var(--bg-hover);
  }
  .chip.on {
    border-color: transparent;
    background: var(--primary);
    color: var(--primary-text);
  }
  .bulk {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    padding: 6px 10px;
    border-top: 1px solid var(--border);
    border-bottom: 1px solid var(--border);
    background: var(--bg-hover);
    font-size: 12.5px;
  }
  .count {
    font-size: 12px;
    font-weight: 600;
    color: var(--primary);
  }
  .bulk .count {
    min-width: 0;
    overflow-wrap: anywhere;
    margin-right: auto;
    font-weight: 600;
  }
  .confirm {
    font-size: 12px;
    color: var(--danger);
  }
  .bulk .confirm {
    width: 100%;
    color: var(--danger);
  }
  .icon-btn.danger {
    color: var(--danger);
    border-color: var(--danger);
  }
  .item.picked {
    box-shadow: inset 3px 0 0 var(--accent, var(--text));
  }
  /* Conversas (spec 40). */
  .n {
    flex: none;
    min-width: 18px;
    padding: 0 5px;
    border-radius: 999px;
    background: var(--bg-hover);
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 600;
    text-align: center;
  }
  .thread.open {
    border-bottom-style: dashed;
  }
  .items li.nested .item {
    padding-left: 32px;
    background: var(--bg-subtle);
  }
  .items li.nested .item:hover {
    background: var(--bg-hover);
  }
  .items li.nested.hint {
    padding: 6px 12px 8px 32px;
    font-size: 12px;
    color: var(--text-faint);
    background: var(--bg-subtle);
  }
  .star.static {
    cursor: default;
    pointer-events: none;
  }
  .icon-btn.active {
    color: var(--primary);
  }
  .more {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-height: 40px;
    padding: 8px;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .more:not(.error) {
    flex-direction: row;
  }
  /* Abas dos editores: só aparecem aqui em janela estreita. */
  .list :global(.draft-tabs) {
    display: none;
  }
  @container reader (max-width: 980px) {
    .narrow-bar {
      display: flex;
    }
  }
  @container reader (max-width: 700px) {
    /* Com a lista à vista, as abas dos editores ficam embaixo dela. */
    .list :global(.draft-tabs) {
      display: flex;
    }
  }
</style>
