<script lang="ts">
  // Chamadas do WhatsApp pelo leitor (spec 53): a faixa de quem está
  // ligando (R2) e a barra da chamada em curso, por cima de tudo na janela
  // principal. Bloqueado, só a barra com "Desligar" (sem nome).
  //
  // Uma linha só, dentro da barra do app (até y = 56): abaixo dela fica a
  // webview nativa do site, por cima da interface. Fica à vista a chamada
  // em curso ou, sem ela, a mais antiga que toca (uma nova não troca os
  // botões sob o ponteiro); as outras que tocam ficam no "+N", que abre a
  // lista e, enquanto aberta, esconde o site (`oncover`, como os modais).
  import { onMount, tick } from "svelte";
  import { Globe, LoaderCircle, Mic, MicOff, Phone, PhoneOff, Video } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import { errorMessage, type WaCallProblem, type WaLiveCall, type WaRing } from "../api";
  import { acceptCall, callErrorText, callState, endCall, muteCall, refreshCalls, rejectCall, watchCalls } from "./calls.svelte";
  import { callClock } from "./callAudio";

  let {
    locked,
    notice,
    onnoticedone,
    onshowing,
    onsite,
    ontoast,
    oncover,
  }: {
    locked: boolean;
    /** O aviso da janela agora: com a faixa à vista, sai nela (R19). */
    notice: { text: string; action?: { label: string; run: () => void } } | null;
    /** A ação do aviso foi usada: o aviso some. */
    onnoticedone: () => void;
    /** A faixa apareceu ou sumiu (ela fica onde os avisos da janela saem). */
    onshowing: (showing: boolean) => void;
    /** Abre o site da conta por cima do leitor (atender pelo site, R4). */
    onsite: (id: string) => void;
    ontoast: (text: string) => void;
    /** A lista das outras chamadas abriu ou fechou (esconde o site, R2). */
    oncover: (open: boolean) => void;
  } = $props();

  onMount(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void watchCalls().then((s) => (gone ? s() : (stop = s)));
    // O relógio da chamada.
    const clock = setInterval(() => (now = Date.now()), 1000);
    return () => {
      gone = true;
      stop?.();
      clearInterval(clock);
      oncover(false);
      onshowing(false);
    };
  });

  // Bloquear e desbloquear relê as chamadas: bloqueado, a lista vem sem
  // nomes; desbloqueado, as que tocam voltam à faixa (R2, R14).
  let lockSeen: boolean | null = null;
  $effect(() => {
    if (lockSeen !== null && lockSeen !== locked) void refreshCalls();
    lockSeen = locked;
  });

  let now = $state(Date.now());
  /** Quando a barra soube dos segundos com som (para contar sozinha). */
  let base = $state<{ call: string; secs: number; at: number } | null>(null);
  $effect(() => {
    const live = callState.view.live;
    if (live?.talkedSecs != null && (base?.call !== live.call || Math.abs(base.secs + (Date.now() - base.at) / 1000 - live.talkedSecs) > 2)) {
      base = { call: live.call, secs: live.talkedSecs, at: Date.now() };
    } else if (!live || live.talkedSecs == null) {
      base = null;
    }
  });
  const elapsed = $derived(base ? base.secs + (now - base.at) / 1000 : null);

  /** As que tocam, da mais nova para a mais antiga (como o backend manda). */
  const ringing = $derived(locked ? [] : callState.view.ringing);
  const live = $derived(callState.view.live);
  const first = $derived(live ? null : (ringing.at(-1) ?? null));
  const others = $derived(live ? ringing : ringing.slice(0, -1));

  let open = $state(false);
  const listOpen = $derived(open && others.length > 0);
  $effect(() => {
    // Sem outras, a lista fecha (e não reabre sozinha na próxima).
    if (!others.length) open = false;
  });
  $effect(() => {
    oncover(listOpen);
  });
  $effect(() => {
    onshowing(!!(first || live));
  });
  /** O aviso que a faixa mostra (bloqueado, nenhum: pode citar uma conversa). */
  const shown = $derived(locked ? null : notice);

  let root = $state<HTMLDivElement | null>(null);
  let toggle = $state<HTMLButtonElement | null>(null);

  /** Esc com o foco na faixa: fecha a lista sem chegar aos atalhos da
   * janela (busca do PDF, resposta no leitor). */
  function onRootKey(e: KeyboardEvent) {
    if (e.key !== "Escape" || !listOpen) return;
    e.stopPropagation();
    open = false;
    toggle?.focus();
  }

  /** Esc com o foco fora (lista aberta pelo mouse, que no WebKit não foca o botão). */
  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape" && listOpen) open = false;
  }

  function onDown(e: PointerEvent) {
    if (listOpen && root && !root.contains(e.target as Node)) open = false;
  }

  /** O foco está num botão da faixa (e não saiu dela por vontade de quem usa). */
  let focusInside = false;

  function onFocusIn() {
    focusInside = true;
  }

  function onFocusOut(e: FocusEvent) {
    const to = e.relatedTarget as Node | null;
    if (to) {
      // A lista fica aberta (é um "mostrar mais", não um menu).
      focusInside = !!root?.contains(to);
      return;
    }
    // Sem destino: o botão saiu da página ou travou (atendida, recusada,
    // outra chamada na frente) e o foco volta à faixa; ou o foco foi para o
    // vazio ou para fora da janela, e fica onde foi.
    const from = e.target as HTMLElement;
    queueMicrotask(() => {
      if (from.isConnected && !(from as HTMLButtonElement).disabled) focusInside = false;
    });
  }

  // O que a faixa mostra mudou: se o botão com o foco sumiu, o foco fica na
  // faixa ("+N" ou o primeiro botão), sem cair no começo da janela. A lista
  // da tela chega depois da resposta do comando, por isso o efeito, e não o
  // fim do clique.
  $effect(() => {
    void [first?.call, live?.call, live?.state.state, others.map((r) => r.call).join(), listOpen, callState.busy];
    void tick().then(() => {
      if (!root) {
        focusInside = false;
        return;
      }
      const el = document.activeElement;
      if (!focusInside || (el && el !== document.body && el.isConnected)) return;
      (toggle ?? root.querySelector<HTMLButtonElement>("button:not(:disabled)"))?.focus();
    });
  });

  function who(name: string | null, chatLocked: boolean): string {
    if (chatLocked) return t("Conversa trancada");
    return name ?? t("Contato do WhatsApp");
  }

  function ringText(r: WaRing): string {
    if (r.locked) return t("Chamada numa conversa trancada");
    return r.video
      ? r.group
        ? t("Chamada de vídeo em grupo")
        : t("Chamada de vídeo")
      : r.group
        ? t("Chamada de voz em grupo")
        : t("Chamada de voz");
  }

  const moreText = $derived(
    others.length === 1
      ? t("+{n}: outra chamada tocando", { n: 1 })
      : t("+{n}: outras chamadas tocando", { n: others.length }),
  );

  function stateText(l: WaLiveCall): string {
    switch (l.state.state) {
      case "calling":
        return t("Chamando…");
      case "ringing":
        return t("Tocando…");
      case "connecting":
        return t("Conectando…");
      case "ended":
        return t("Chamada encerrada");
      default:
        return elapsed != null ? callClock(elapsed) : t("Em chamada");
    }
  }

  function problemText(p: WaCallProblem): string {
    switch (p) {
      case "network":
        return t("Sem conexão com o servidor de chamadas.");
      case "codec":
        return t("O som da outra pessoa chega, mas o leitor não consegue tocar.");
      case "stalled":
        return t("O som da outra pessoa parou de chegar.");
      default:
        return t("A chamada não conseguiu montar o som.");
    }
  }

  async function answer(r: WaRing) {
    try {
      await acceptCall(r);
    } catch (e) {
      const text = callErrorText(e);
      if (text) ontoast(text);
    }
  }

  async function reject(r: WaRing) {
    try {
      await rejectCall(r);
    } catch (e) {
      ontoast(errorMessage(e));
    }
  }

  function site(r: WaRing) {
    // A lista aberta esconderia o site que vai abrir.
    open = false;
    onsite(r.id);
  }

  async function hangUp() {
    try {
      await endCall();
    } catch (e) {
      ontoast(errorMessage(e));
    }
  }

  async function toggleMute(l: WaLiveCall) {
    try {
      await muteCall(!l.muted);
    } catch (e) {
      ontoast(errorMessage(e));
    }
  }
</script>

<svelte:window onkeydown={onKey} onpointerdown={onDown} />

{#snippet more()}
  {#if others.length}
    <button
      bind:this={toggle}
      class="more-toggle"
      aria-expanded={listOpen}
      aria-controls={listOpen ? "wa-calls-more" : undefined}
      title={moreText}
      aria-label={moreText}
      onclick={() => (open = !open)}
    >
      <span class="pulse"><Phone size={14} /></span>+{others.length}
    </button>
  {/if}
{/snippet}

<!-- O aviso da janela no lugar da linha de estado (R19). `announce`: fora de
     uma região que já anuncia as mudanças. -->
{#snippet noticeLine(announce: boolean)}
  {#if shown}
    {@const action = shown.action}
    <span class="notice-row">
      <span class="notice" role={announce ? "status" : undefined} title={shown.text}>{shown.text}</span>
      {#if action}
        <button
          class="notice-action"
          onclick={() => {
            action.run();
            onnoticedone();
          }}>{action.label}</button
        >
      {/if}
    </span>
  {/if}
{/snippet}

{#snippet ringCard(r: WaRing, main: boolean)}
  <div class="call ring" role="group" aria-label={`${who(r.name, r.locked)}: ${ringText(r)}`}>
    <span class="icon">{#if r.video}<Video size={14} />{:else}<Phone size={14} />{/if}</span>
    <!-- A principal é anunciada ao chegar, sem tirar o foco de quem digita;
         as da lista já foram anunciadas pelo aviso escondido. -->
    <div class="who" role={main ? "alert" : undefined}>
      <strong>{who(r.name, r.locked)}</strong>
      {#if main && shown}
        {@render noticeLine(false)}
      {:else}
        <span class="state">{ringText(r)}{r.account ? ` · ${r.account}` : ""}</span>
      {/if}
    </div>
    <div class="actions">
      {#if r.answerable && !live}
        <button class="answer" title={t("Atender")} disabled={callState.busy} onclick={() => answer(r)}>
          {#if callState.busy}<LoaderCircle size={14} class="spin" />{:else}<Phone size={14} />{/if}
          <span class="label">{t("Atender")}</span>
        </button>
      {/if}
      <button class="plain" title={t("Atender pelo site do WhatsApp")} onclick={() => site(r)}>
        <Globe size={14} />
        <span class="label">{r.answerable ? t("Pelo site") : t("Atender pelo site")}</span>
      </button>
      <button class="decline" title={t("Recusar")} onclick={() => reject(r)}>
        <PhoneOff size={14} />
        <span class="label">{t("Recusar")}</span>
      </button>
      {#if main}{@render more()}{/if}
    </div>
  </div>
{/snippet}

<!-- As que tocam escondidas no "+N" também são anunciadas ao chegar. -->
<div class="sr-only" role="alert" aria-atomic="false">
  {#each others as r (r.id + r.call)}<p>{who(r.name, r.locked)}: {ringText(r)}</p>{/each}
</div>

{#if first || live}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="calls" class:over-lock={locked} class:wide={shown} bind:this={root} onkeydown={onRootKey} onfocusin={onFocusIn} onfocusout={onFocusOut}>
    {#if live}
      <div class="call live" role="group" aria-label={t("Chamada em andamento")}>
        <span class="icon on"><Phone size={14} /></span>
        <div class="who">
          <strong>{locked ? t("Chamada do WhatsApp") : who(live.name, false)}</strong>
          <!-- O relógio não é anunciado a cada segundo; as mudanças sim. Com
               problema, a linha do problema toma o lugar (uma linha só). -->
          <span
            class="state"
            class:sr-only={(callState.trouble && !locked) || shown}
            aria-live={live.state.state === "active" ? "off" : "polite"}>{stateText(live)}</span
          >
          {#if shown}
            {@render noticeLine(true)}
          {:else if callState.trouble && !locked}
            <span class="trouble" role="status" title={problemText(callState.trouble)}>{problemText(callState.trouble)}</span>
          {/if}
        </div>
        {#if !locked}
          <button
            class="round"
            class:pressed={live.muted}
            aria-pressed={live.muted}
            title={live.muted ? t("Ligar o microfone") : t("Silenciar o microfone")}
            aria-label={live.muted ? t("Ligar o microfone") : t("Silenciar o microfone")}
            onclick={() => toggleMute(live)}
          >
            {#if live.muted}<MicOff size={16} />{:else}<Mic size={16} />{/if}
          </button>
        {/if}
        <button class="round end" title={t("Desligar a chamada")} aria-label={t("Desligar a chamada")} onclick={hangUp}>
          <PhoneOff size={16} />
        </button>
        {@render more()}
      </div>
    {:else if first}
      {#key first.id + first.call}
        {@render ringCard(first, true)}
      {/key}
    {/if}
    {#if listOpen}
      <div id="wa-calls-more" class="more" role="group" aria-label={t("Outras chamadas tocando")}>
        {#each others as r (r.id + r.call)}
          {@render ringCard(r, false)}
        {/each}
      </div>
    {/if}
  </div>
{/if}

<style>
  /* Até y = 56 (a barra do app): 6 + 44 de altura. */
  .calls {
    position: fixed;
    top: 6px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 70;
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: min(520px, calc(100vw - 32px));
    /* A área vazia ao lado da barra estreita não pega cliques da barra do app. */
    pointer-events: none;
  }
  .calls.over-lock {
    z-index: 1000;
  }
  /* Com um aviso, a faixa alarga para o texto caber numa linha. */
  .calls.wide {
    width: min(760px, calc(100vw - 32px));
  }
  .call {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 8px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--bg);
    color: var(--text);
    box-shadow: var(--shadow-pop);
    pointer-events: auto;
  }
  /* Em chamada, a barra ocupa só o necessário (cobre menos a barra do app). */
  .call.live {
    align-self: center;
    max-width: 100%;
  }
  .call.live .who {
    flex: 0 1 auto;
    min-width: 90px;
  }
  .icon {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    background: var(--bg-hover);
    flex: none;
  }
  .icon.on {
    background: #16a34a;
    color: #fff;
  }
  .ring .icon,
  .more-toggle .pulse {
    animation: pulse 1.2s ease-in-out infinite;
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 60px;
    flex: 1 1 0;
  }
  .who strong {
    font-size: 13px;
    line-height: 17px;
  }
  .who strong,
  .state,
  .trouble {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .state,
  .trouble {
    font-size: 12px;
    line-height: 15px;
  }
  .state {
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }
  .trouble {
    color: var(--danger);
  }
  .notice-row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .notice {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    line-height: 15px;
    font-weight: 600;
    color: var(--text);
  }
  .notice-action {
    flex: none;
    padding: 0 4px;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    font-size: 12px;
    line-height: 15px;
    font-weight: 600;
    text-decoration: underline;
    cursor: pointer;
  }
  .actions {
    display: flex;
    gap: 6px;
    flex: none;
  }
  .actions button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    height: 32px;
    padding: 0 10px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 13px;
    white-space: nowrap;
    cursor: pointer;
  }
  /* Cores fixas: branco sobre elas passa de 4,5:1 em todos os temas (o
     `--danger` do tema escuro é claro demais para texto branco). */
  .actions .answer {
    background: #15803d;
    border-color: #15803d;
    color: #fff;
  }
  .actions .decline {
    background: #dc2626;
    border-color: #dc2626;
    color: #fff;
  }
  .actions button:hover:not(:disabled),
  .more-toggle:hover {
    filter: brightness(0.95);
  }
  .actions button:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .round {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
    flex: none;
  }
  .round.pressed {
    background: var(--bg-active);
  }
  .round.end {
    background: #dc2626;
    border-color: #dc2626;
    color: #fff;
  }
  /* Também dentro das ações (o cartão principal), por isso o seletor composto. */
  .actions .more-toggle,
  .more-toggle {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 32px;
    padding: 0 8px;
    border-radius: 16px;
    border: 1px solid #16a34a;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 13px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    cursor: pointer;
    flex: none;
  }
  .more-toggle .pulse {
    display: grid;
    color: #16a34a;
  }
  .more-toggle[aria-expanded="true"] {
    background: var(--bg-active);
  }
  .more {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: calc(100vh - 80px);
    overflow-y: auto;
    /* Espaço para a sombra dos cartões, que a rolagem cortaria. */
    margin: 0 -6px;
    padding: 0 6px 8px;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  :global(.calls .spin) {
    animation: spin 1s linear infinite;
  }
  /* Estreita: os botões das ações só com o ícone (o nome fica para o leitor de tela). */
  @media (max-width: 600px) {
    .actions button:not(.more-toggle) {
      width: 32px;
      padding: 0;
    }
    .label {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip: rect(0 0 0 0);
      white-space: nowrap;
    }
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @keyframes pulse {
    50% {
      transform: scale(1.08);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .ring .icon,
    .more-toggle .pulse,
    :global(.calls .spin) {
      animation: none;
    }
  }
</style>
