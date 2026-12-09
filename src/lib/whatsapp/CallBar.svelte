<script lang="ts">
  // Chamadas do WhatsApp pelo leitor (spec 53): a faixa de quem está
  // ligando (R2) e a barra da chamada em curso, por cima de tudo na janela
  // principal. Bloqueado, só a barra com "Desligar" (sem nome).
  import { onMount } from "svelte";
  import { Globe, LoaderCircle, Mic, MicOff, Phone, PhoneOff, Video } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import { errorMessage, type WaCallProblem, type WaLiveCall, type WaRing } from "../api";
  import { acceptCall, callState, endCall, isMicError, muteCall, rejectCall, watchCalls } from "./calls.svelte";
  import { callClock } from "./callAudio";

  let {
    locked,
    onsite,
    ontoast,
  }: {
    locked: boolean;
    /** Abre o site da conta por cima do leitor (atender pelo site, R4). */
    onsite: (id: string) => void;
    ontoast: (text: string) => void;
  } = $props();

  onMount(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void watchCalls().then((s) => (gone ? s() : (stop = s)));
    // O relógio da chamada.
    const tick = setInterval(() => (now = Date.now()), 1000);
    return () => {
      gone = true;
      stop?.();
      clearInterval(tick);
    };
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

  const ringing = $derived(locked ? [] : callState.view.ringing);
  const live = $derived(callState.view.live);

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
      if (isMicError(e)) ontoast(t("Sem acesso ao microfone."));
      else if (!(e instanceof Error && e.message === "busy")) ontoast(errorMessage(e));
    }
  }

  async function reject(r: WaRing) {
    try {
      await rejectCall(r);
    } catch (e) {
      ontoast(errorMessage(e));
    }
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

{#if ringing.length || live}
  <div class="calls" class:over-lock={locked}>
    {#if live}
      <div class="call live" role="group" aria-label={t("Chamada em andamento")}>
        <span class="icon on"><Phone size={16} /></span>
        <div class="who">
          <strong>{locked ? t("Chamada do WhatsApp") : who(live.name, false)}</strong>
          <!-- O relógio não é anunciado a cada segundo; as mudanças sim. -->
          <span class="state" aria-live={live.state.state === "active" ? "off" : "polite"}>{stateText(live)}</span>
          {#if callState.trouble && !locked}
            <span class="trouble" role="status">{problemText(callState.trouble)}</span>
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
      </div>
    {/if}
    {#each ringing as r (r.id + r.call)}
      <!-- Anunciada ao chegar, sem tirar o foco de quem está digitando. -->
      <div class="call ring" role="group" aria-label={ringText(r)}>
        <span class="icon">{#if r.video}<Video size={16} />{:else}<Phone size={16} />{/if}</span>
        <div class="who" role="alert">
          <strong>{who(r.name, r.locked)}</strong>
          <span class="state">{ringText(r)}{r.account ? ` · ${r.account}` : ""}</span>
        </div>
        <div class="actions">
          {#if r.answerable && !live}
            <button class="answer" disabled={callState.busy} onclick={() => answer(r)}>
              {#if callState.busy}<LoaderCircle size={14} class="spin" />{:else}<Phone size={14} />{/if}
              {t("Atender")}
            </button>
          {/if}
          <button class="plain" title={t("Atender pelo site do WhatsApp")} onclick={() => onsite(r.id)}>
            <Globe size={14} />
            {r.answerable ? t("Pelo site") : t("Atender pelo site")}
          </button>
          <button class="decline" onclick={() => reject(r)}>
            <PhoneOff size={14} />
            {t("Recusar")}
          </button>
        </div>
      </div>
    {/each}
  </div>
{/if}

<style>
  .calls {
    position: fixed;
    top: 9px;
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
  .call {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    padding: 8px 10px;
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
    flex-wrap: nowrap;
    max-width: 100%;
  }
  .call.live .who {
    flex: 0 1 auto;
    min-width: 110px;
  }
  .icon {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    background: var(--bg-hover);
    flex: none;
  }
  .icon.on {
    background: #16a34a;
    color: #fff;
  }
  .ring .icon {
    animation: pulse 1.2s ease-in-out infinite;
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1 1 140px;
  }
  .who strong {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .state {
    color: var(--text-muted);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .trouble {
    color: var(--danger);
    font-size: 12px;
  }
  .actions {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .actions button {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 6px 10px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  .actions .answer {
    background: #16a34a;
    border-color: #16a34a;
    color: #fff;
  }
  .actions .decline {
    background: var(--danger);
    border-color: var(--danger);
    color: #fff;
  }
  .actions button:hover:not(:disabled) {
    filter: brightness(0.95);
  }
  .actions button:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .round {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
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
    background: var(--danger);
    border-color: var(--danger);
    color: #fff;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  :global(.calls .spin) {
    animation: spin 1s linear infinite;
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
    :global(.calls .spin) {
      animation: none;
    }
  }
</style>
