<script lang="ts">
  // Lista "Etiquetas" da conta (spec 57, R3 a R5): todas as mensagens
  // etiquetadas, com filtro por nome, por conversa e por texto; o clique
  // leva à mensagem e, quando ela não está mais na conversa, a cópia
  // guardada com a etiqueta aparece aqui mesmo.
  import { ArrowLeft, AudioLines, Ban, LoaderCircle, MessageCircle, Pencil, Play, Search, StickyNote, Tag, X } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { locale, t } from "../i18n.svelte";
  import type { WaLabel } from "../api";
  import { duration, kindLabel, phoneOf, summary } from "./format";
  import { canTranscribe, filterLabels, isAudio, labelCounts } from "./labels";

  let {
    labels,
    chat,
    focus = null,
    onopen,
    onedit,
    onaudio,
    hearing = null,
    hearingText = "",
    ontranscribe,
    oncanceltranscribe,
    emptyText = "",
    missingText = "",
    onclose,
  }: {
    labels: WaLabel[];
    /** Conversa aberta agora (para "Só desta conversa"). */
    chat: string | null;
    /** Etiqueta a mostrar inteira; `missing`: a mensagem não está mais
     *  guardada na conversa. Pode mudar com a lista aberta. */
    focus?: { key: string; missing: boolean } | null;
    onopen: (label: WaLabel) => void;
    onedit: (label: WaLabel) => void;
    /** A cópia do áudio em `data:`. */
    onaudio: (label: WaLabel) => Promise<string>;
    /** Transcrição em andamento no app (spec 58): conversa e mensagem. */
    hearing?: { chat: string; msg: string } | null;
    /** O andamento dela, já em texto. */
    hearingText?: string;
    /** Transcreve o áudio da etiqueta; a falha vem como exceção. */
    ontranscribe: (label: WaLabel) => Promise<void>;
    oncanceltranscribe: () => void;
    /** Textos de quem não é o WhatsApp (spec 60): a lista vazia e o aviso
     *  de que a mensagem não foi achada na conversa. */
    emptyText?: string;
    missingText?: string;
    onclose: () => void;
  } = $props();

  let query = $state("");
  let name = $state("");
  let onlyChat = $state(false);
  // svelte-ignore state_referenced_locally
  let shownKey = $state<string | null>(focus?.key ?? null);
  /** Aberta porque a mensagem saiu da conversa (o aviso diz isso). */
  // svelte-ignore state_referenced_locally
  let missing = $state(focus?.missing ?? false);
  // O pedido pode chegar com a lista já aberta (clique num item).
  $effect(() => {
    if (!focus) return;
    shownKey = focus.key;
    missing = focus.missing;
    audioError = "";
  });

  const counts = $derived(labelCounts(labels));
  const list = $derived(filterLabels(labels, { name: name || null, chat: onlyChat ? chat : null, query }));
  const shown = $derived(shownKey ? (labels.find((l) => l.key === shownKey) ?? null) : null);
  const hasChat = $derived(!!chat && labels.some((l) => l.chat === chat));

  // O nome escolhido deixou de existir (última etiqueta dele saiu).
  $effect(() => {
    if (name && !counts.some((c) => c.name === name)) name = "";
  });

  function stamp(secs: number) {
    return new Date(secs * 1000).toLocaleString(locale(), { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });
  }
  function dayOf(secs: number) {
    return new Date(secs * 1000).toLocaleDateString(locale(), { day: "2-digit", month: "2-digit", year: "numeric" });
  }
  function author(l: WaLabel) {
    if (l.msg.fromMe) return t("Você");
    if (!l.group) return "";
    return l.msg.senderName?.trim() || phoneOf(l.msg.sender) || t("Participante");
  }
  function title(l: WaLabel) {
    return l.chatName || (l.group ? t("Grupo sem nome") : t("Contato sem nome"));
  }
  /** O resto da linha depois do nome da conversa, com o separador. */
  function rest(parts: string[]) {
    return parts
      .filter(Boolean)
      .map((x) => ` · ${x}`)
      .join("");
  }
  function line(l: WaLabel) {
    if (l.msg.revoked) return "";
    if (isAudio(l.msg)) return [kindLabel(l.msg.kind), duration(l.msg.seconds)].filter(Boolean).join(" · ");
    return summary(l.msg.kind, l.msg.text, l.msg.fileName);
  }

  // Cópia do áudio tocando (um `data:` por etiqueta, só enquanto aberta).
  let audio = $state<Record<string, string>>({});
  let audioBusy = $state<string | null>(null);
  let audioError = $state("");
  async function play(l: WaLabel) {
    if (audioBusy) return;
    audioBusy = l.key;
    audioError = "";
    try {
      const data = await onaudio(l);
      audio = { ...audio, [l.key]: data };
    } catch (err) {
      audioError = typeof err === "string" ? err : err instanceof Error ? err.message : String(err);
    } finally {
      audioBusy = null;
    }
  }

  /** Transcreve pela cópia guardada (spec 58, R6): o texto chega com a
   *  lista de etiquetas, que o leitor pede de novo. */
  async function hear(l: WaLabel) {
    audioError = "";
    try {
      await ontranscribe(l);
    } catch (err) {
      audioError = typeof err === "string" ? err : err instanceof Error ? err.message : String(err);
    }
  }

  function back() {
    shownKey = null;
    missing = false;
    audioError = "";
  }
</script>

<Modal {onclose} label={t("Etiquetas")} width={560}>
  <div class="labels">
    {#if shown}
      <header class="head">
        <button class="icon-btn ghost" onclick={back} aria-label={t("Voltar à lista de etiquetas")} title={t("Voltar à lista de etiquetas")}><ArrowLeft size={16} /></button>
        <h2>{t("Etiqueta")}</h2>
        <button class="icon-btn ghost" onclick={onclose} aria-label={t("Fechar")} title={t("Fechar")}><X size={16} /></button>
      </header>
      <div class="detail">
        <p class="row">
          <span class="tag"><Tag size={12} /> <span class="tag-name">{shown.name}</span></span>
          <span class="when">{t("posta em {data}", { data: stamp(shown.at) })}</span>
        </p>
        {#if missing && !shown.msg.revoked}
          <p class="notice" role="status">{missingText || t("Esta mensagem não está mais guardada na conversa. Abaixo, a cópia guardada com a etiqueta.")}</p>
        {/if}
        <p class="from">
          <strong>{title(shown)}</strong>{rest([author(shown), stamp(shown.msg.ts)])}
        </p>
        {#if shown.msg.revoked}
          <p class="gone"><Ban size={13} /> {t("A mensagem foi apagada por quem enviou; a cópia saiu junto.")}</p>
        {:else}
          {#if isAudio(shown.msg)}
            {#if audio[shown.key]}
              <!-- svelte-ignore a11y_media_has_caption -->
              <audio class="player" controls autoplay src={audio[shown.key]}></audio>
            {:else if shown.audio}
              <button class="btn" onclick={() => play(shown)} disabled={audioBusy !== null}>
                {#if audioBusy === shown.key}<LoaderCircle size={14} class="spin" />{:else}<Play size={14} />{/if}
                {line(shown)}
              </button>
            {:else}
              <p class="copy">{line(shown)}</p>
              <p class="notice">{t("A cópia do áudio não foi guardada neste computador (sem conexão, áudio acima de 16 MB ou espaço das cópias cheio). Se a mensagem ainda estiver na conversa, tocar o áudio lá tenta guardar de novo.")}</p>
            {/if}
            {#if hearing?.chat === shown.chat && hearing.msg === shown.msg.id}
              <p class="heard-busy" role="status">
                <LoaderCircle size={14} class="spin" />
                <span>{hearingText}</span>
                <button class="btn" onclick={oncanceltranscribe}>{t("Cancelar")}</button>
              </p>
            {:else}
              {#if shown.msg.transcript}
                <p class="copy text">{shown.msg.transcript}</p>
                <p class="heard-note"><AudioLines size={12} /> {t("Transcrito neste computador; pode ter erros.")}</p>
              {/if}
              {#if shown.audio && canTranscribe(shown.msg)}
                <button class="btn heard-ask" onclick={() => hear(shown)} disabled={!!hearing}>
                  <AudioLines size={14} /> {shown.msg.transcript ? t("Transcrever de novo") : t("Transcrever")}
                </button>
              {/if}
            {/if}
          {:else if shown.msg.kind !== "text"}
            <p class="copy">{kindLabel(shown.msg.kind, shown.msg.fileName)}</p>
          {/if}
          {#if shown.msg.text}
            <p class="copy text">{shown.msg.text}</p>
          {/if}
        {/if}
        {#if audioError}<p class="error" role="alert">{audioError}</p>{/if}
        {#if shown.note}
          <p class="note"><StickyNote size={13} /> <span>{shown.note}</span></p>
        {/if}
        <div class="dialog-actions">
          <button class="btn" onclick={() => onedit(shown)}><Pencil size={14} /> {t("Mudar a etiqueta")}</button>
          {#if !missing}
            <button class="btn btn-primary" onclick={() => onopen(shown)}><MessageCircle size={14} /> {t("Abrir na conversa")}</button>
          {/if}
        </div>
      </div>
    {:else}
      <header class="head">
        <h2><Tag size={16} /> {t("Etiquetas")}</h2>
        <button class="icon-btn ghost" onclick={onclose} aria-label={t("Fechar")} title={t("Fechar")}><X size={16} /></button>
      </header>
      {#if labels.length}
        <div class="filters">
          <div class="search">
            <Search size={14} />
            <!-- svelte-ignore a11y_autofocus -->
            <input type="search" bind:value={query} placeholder={t("Buscar nas etiquetas")} aria-label={t("Buscar nas etiquetas")} autofocus />
          </div>
          <select class="names" bind:value={name} aria-label={t("Filtrar por etiqueta")}>
            <option value="">{t("Todas as etiquetas ({n})", { n: labels.length })}</option>
            {#each counts as c (c.name)}
              <option value={c.name}>{c.name} ({c.count})</option>
            {/each}
          </select>
          {#if hasChat}
            <label class="only"><input type="checkbox" bind:checked={onlyChat} /> <span>{t("Só desta conversa")}</span></label>
          {/if}
        </div>
      {/if}
      <ul class="list" aria-label={t("Mensagens etiquetadas")}>
        {#each list as l (l.key)}
          <li class="item">
            <button class="open" onclick={() => onopen(l)} title={t("Abrir na conversa")}>
              <span class="row">
                <span class="tag"><Tag size={12} /> <span class="tag-name">{l.name}</span></span>
                <span class="when">{stamp(l.at)}</span>
              </span>
              <span class="from">
                <strong>{title(l)}</strong>{rest([author(l), t("mensagem de {data}", { data: dayOf(l.msg.ts) })])}
              </span>
              {#if l.msg.revoked}
                <span class="gone"><Ban size={12} /> {t("Mensagem apagada")}</span>
              {:else}
                <span class="snippet">{line(l) || t("Mensagem")}</span>
                {#if l.msg.transcript}<span class="note heard"><AudioLines size={12} /> <span>{l.msg.transcript}</span></span>{/if}
                {#if l.audioMissing}<span class="warn">{t("Sem a cópia do áudio neste computador.")}</span>{/if}
              {/if}
              {#if l.note}<span class="note"><StickyNote size={12} /> <span>{l.note}</span></span>{/if}
            </button>
            <span class="side">
              <button class="icon-btn ghost" onclick={() => ((shownKey = l.key), (missing = false))} aria-label={t("Ver a cópia guardada de {nome}", { nome: l.name })} title={t("Ver a cópia guardada")}>
                {#if l.audio}<Play size={15} />{:else}<StickyNote size={15} />{/if}
              </button>
              <button class="icon-btn ghost" onclick={() => onedit(l)} aria-label={t("Mudar a etiqueta {nome}", { nome: l.name })} title={t("Mudar a etiqueta")}><Pencil size={15} /></button>
            </span>
          </li>
        {:else}
          <li class="empty">
            {#if labels.length}
              {t("Nada encontrado.")}
            {:else}
              {emptyText || t("Nenhuma mensagem etiquetada ainda. No menu de uma mensagem, escolha \"Etiquetar…\" para marcar o assunto dela; a etiqueta guarda a data e uma cópia do texto ou do áudio.")}
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</Modal>

<style>
  .labels {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
  }
  .head h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1;
    margin: 0;
    font-size: 17px;
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1 1 180px;
    min-width: 0;
    padding: 6px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    color: var(--text-muted);
  }
  .search:focus-within {
    border-color: var(--primary);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
    font: inherit;
  }
  .names {
    flex: 0 1 200px;
    min-width: 0;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .only {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    cursor: pointer;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: min(460px, 60vh);
    overflow-y: auto;
  }
  .item {
    display: flex;
    align-items: flex-start;
    gap: 4px;
    border-top: 1px solid var(--border);
  }
  .item:first-child {
    border-top: 0;
  }
  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 8px 6px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    font: inherit;
    text-align: start;
    cursor: pointer;
  }
  .open:hover,
  .open:focus-visible {
    background: var(--bg-hover);
  }
  .side {
    display: flex;
    gap: 2px;
    padding-top: 6px;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    margin: 0;
  }
  .tag {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    padding: 1px 8px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--primary) 14%, transparent);
    color: var(--text);
    font-size: 12.5px;
    font-weight: 600;
  }
  .tag :global(svg) {
    flex-shrink: 0;
    color: var(--primary);
  }
  .tag-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .when {
    font-size: 12px;
    color: var(--text-muted);
  }
  .from {
    margin: 0;
    font-size: 12.5px;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
  .from strong {
    color: var(--text);
    font-weight: 600;
  }
  .snippet {
    font-size: 13.5px;
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow-wrap: anywhere;
  }
  .note {
    display: flex;
    align-items: flex-start;
    gap: 5px;
    margin: 0;
    font-size: 12.5px;
    color: var(--text-muted);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .note :global(svg) {
    flex-shrink: 0;
    margin-top: 2px;
  }
  .open .note span {
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }
  .heard-note,
  .heard-busy {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin: 0;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .heard-ask {
    align-self: flex-start;
  }
  .gone {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    margin: 0;
    font-size: 13px;
    font-style: italic;
    color: var(--text-muted);
  }
  .warn {
    font-size: 12px;
    color: var(--warn-text);
  }
  .empty {
    padding: 18px 8px;
    text-align: center;
    font-size: 13.5px;
    color: var(--text-muted);
  }
  .detail {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .notice {
    margin: 0;
    padding: 6px 10px;
    border: 1px solid var(--warn-border);
    border-radius: 8px;
    background: var(--warn-bg);
    color: var(--warn-text);
    font-size: 12.5px;
  }
  .copy {
    margin: 0;
    font-size: 14px;
    overflow-wrap: anywhere;
  }
  .copy.text {
    max-height: min(300px, 40vh);
    overflow-y: auto;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-subtle);
    white-space: pre-wrap;
    user-select: text;
  }
  .player {
    width: 100%;
  }
  .error {
    margin: 0;
    font-size: 13px;
    color: var(--danger);
  }
  .dialog-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 6px;
  }
  .dialog-actions .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .detail .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    align-self: flex-start;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .labels :global(.spin) {
    animation: labels-spin 1s linear infinite;
  }
  @keyframes labels-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
