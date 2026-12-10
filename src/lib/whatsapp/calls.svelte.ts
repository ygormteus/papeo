// Chamadas do WhatsApp pelo leitor (spec 53), na janela principal: o que
// toca, a chamada em curso e o som dela. Um estado só para a faixa e o botão
// de ligar das conversas.
import { Channel } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, errorMessage, type WaCallProblem, type WaCalls, type WaRing } from "../api";
import { t } from "../i18n.svelte";
import { CallAudio, MicError } from "./callAudio";

export const CALL_EVENT = "papeo://wa-call";

export const callState = $state<{
  view: WaCalls;
  /** Atendendo ou ligando (botões travados). */
  busy: boolean;
  /** Último aviso da chamada em curso (some sozinho). */
  trouble: WaCallProblem | null;
}>({ view: { ringing: [], live: null }, busy: false, trouble: null });

let audio: CallAudio | null = null;
let troubleTimer: ReturnType<typeof setTimeout> | undefined;
let seq = 0;
/** A primeira leitura que valer ainda confere a chamada órfã (R18). */
let orphanCheck = false;

function closeAudio() {
  audio?.close();
  audio = null;
}

/** Relê as chamadas; sem chamada em curso, o microfone fecha. */
export async function refreshCalls() {
  const n = ++seq;
  let view: WaCalls;
  try {
    view = await api.waCalls();
  } catch {
    return;
  }
  if (n !== seq) return;
  callState.view = view;
  if (!view.live && !callState.busy) closeAudio();
  if (orphanCheck) {
    orphanCheck = false;
    // A janela recarregou no meio de uma chamada: o som dela ficou na página
    // anterior e não volta; a chamada acaba (R18). Na primeira leitura que
    // vale (uma mais nova pode passar na frente, e a que falha não conta).
    if (view.live && !audio && !callState.busy) void endCall().catch(() => {});
  }
}

/** Escuta as mudanças (a faixa chama no começo; devolve como parar). */
export async function watchCalls(): Promise<UnlistenFn> {
  const stop = await listen<{ id: string; state?: { state: string; problem?: WaCallProblem } }>(CALL_EVENT, (e) => {
    const s = e.payload.state;
    if (s?.state === "trouble" && s.problem) {
      callState.trouble = s.problem;
      clearTimeout(troubleTimer);
      troubleTimer = setTimeout(() => (callState.trouble = null), 8000);
    } else if (s?.state === "active") {
      callState.trouble = null;
    }
    void refreshCalls();
  });
  orphanCheck = true;
  void refreshCalls();
  return () => {
    stop();
    clearTimeout(troubleTimer);
  };
}

/** Abre o som e começa (atender ou ligar); falhou, o som fecha. */
async function withAudio(run: (speaker: Channel<ArrayBuffer>) => Promise<unknown>) {
  if (callState.busy || audio) throw new Error("busy");
  callState.busy = true;
  try {
    const opened = await CallAudio.open((bytes) => void api.waCallMic(bytes).catch(() => {}));
    audio = opened;
    const speaker = new Channel<ArrayBuffer>();
    // Só o som desta chamada (um canal velho não toca na nova).
    speaker.onmessage = (buf) => {
      if (buf instanceof ArrayBuffer && audio === opened) opened.play(buf);
    };
    await run(speaker);
  } catch (e) {
    closeAudio();
    throw e;
  } finally {
    callState.busy = false;
    void refreshCalls();
  }
}

export const acceptCall = (r: WaRing) => withAudio((speaker) => api.waCallAccept(r.id, r.call, speaker));

export const startCall = (id: string, chat: string) => withAudio((speaker) => api.waCallStart(id, chat, speaker));

export async function rejectCall(r: WaRing) {
  try {
    await api.waCallReject(r.id, r.call);
  } finally {
    void refreshCalls();
  }
}

export async function endCall() {
  try {
    await api.waCallEnd();
  } finally {
    closeAudio();
    void refreshCalls();
  }
}

export async function muteCall(muted: boolean) {
  audio?.mute(muted);
  try {
    await api.waCallMute(muted);
  } catch (e) {
    audio?.mute(!muted);
    throw e;
  } finally {
    void refreshCalls();
  }
}

/** O que dizer de uma falha ao atender ou ligar (spec 53, R17); `null`:
 * nada a dizer (outra chamada já está sendo aberta). */
export function callErrorText(e: unknown): string | null {
  if (e instanceof MicError) {
    // O nome que o navegador dá ao erro (`NotAllowedError`…), quando dá.
    const name = String((e.cause as { name?: unknown } | null | undefined)?.name ?? "");
    if (name === "NotAllowedError" || name === "SecurityError") return t("Sem acesso ao microfone. Libere o Papeo nos ajustes de privacidade.");
    if (name === "NotFoundError" || name === "OverconstrainedError") return t("Sem acesso ao microfone: nenhum microfone encontrado.");
    return /^[A-Za-z]{1,40}$/.test(name) ? t("Sem acesso ao microfone ({erro}).", { erro: name }) : t("Sem acesso ao microfone.");
  }
  if (e instanceof Error && e.message === "busy") return null;
  return errorMessage(e);
}
