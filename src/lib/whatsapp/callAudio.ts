// Microfone e alto-falante de uma chamada do WhatsApp (spec 53) na janela
// principal: o sistema cuida do cancelamento de eco, da redução de ruído e
// do ganho; `callWorklet.js` converte para os blocos da biblioteca.
import workletUrl from "./callWorklet.js?url";

/** Amostras por bloco (60 ms a 16 kHz) e bytes (`i16` little-endian). */
export const CALL_FRAME = 960;
export const CALL_FRAME_BYTES = CALL_FRAME * 2;

/** "1:05", "12:40", "1:02:03". */
export function callClock(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const two = (n: number) => String(n).padStart(2, "0");
  return h ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
}

/** O microfone não abriu (recusado, sem aparelho, ocupado, sem suporte). */
export class MicError extends Error {
  constructor(cause: unknown) {
    super("mic", { cause });
    this.name = "MicError";
  }
}

export class CallAudio {
  private constructor(
    private ctx: AudioContext,
    private stream: MediaStream,
    private mic: AudioWorkletNode,
    private speaker: AudioWorkletNode,
    private sink: GainNode,
  ) {}

  /** Abre o microfone e o alto-falante; `onframe` recebe cada bloco
   * (bytes de um `Int16Array`: little-endian em todas as máquinas do app). */
  static async open(onframe: (bytes: Uint8Array) => void): Promise<CallAudio> {
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1 },
      });
    } catch (e) {
      throw new MicError(e);
    }
    let ctx: AudioContext | null = null;
    try {
      ctx = new AudioContext({ latencyHint: "interactive" });
      await ctx.audioWorklet.addModule(workletUrl);
      const source = ctx.createMediaStreamSource(stream);
      const mic = new AudioWorkletNode(ctx, "papeo-mic", { numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [1] });
      // A saída do microfone vai muda ao destino: só para o nó rodar.
      const sink = ctx.createGain();
      sink.gain.value = 0;
      source.connect(mic);
      mic.connect(sink);
      sink.connect(ctx.destination);
      mic.port.onmessage = (e) => {
        if (e.data instanceof ArrayBuffer && e.data.byteLength === CALL_FRAME_BYTES) onframe(new Uint8Array(e.data));
      };
      const speaker = new AudioWorkletNode(ctx, "papeo-speaker", { numberOfInputs: 0, numberOfOutputs: 1, outputChannelCount: [1] });
      speaker.connect(ctx.destination);
      if (ctx.state === "suspended") await ctx.resume();
      return new CallAudio(ctx, stream, mic, speaker, sink);
    } catch (e) {
      stream.getTracks().forEach((tr) => tr.stop());
      void ctx?.close().catch(() => {});
      throw e;
    }
  }

  /** Som da outra pessoa (bytes `i16` little-endian, 16 kHz). */
  play(bytes: ArrayBuffer) {
    if (bytes.byteLength % 2 === 0) this.speaker.port.postMessage(bytes, [bytes]);
  }

  /** Mudo manda silêncio (o som do microfone não sai da janela). */
  mute(muted: boolean) {
    this.mic.port.postMessage({ muted });
  }

  close() {
    this.stream.getTracks().forEach((tr) => tr.stop());
    this.mic.port.onmessage = null;
    for (const node of [this.mic, this.speaker, this.sink]) node.disconnect();
    void this.ctx.close().catch(() => {});
  }
}
