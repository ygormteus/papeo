// Testa o som das chamadas do WhatsApp (`src/lib/whatsapp/callWorklet.js`,
// spec 53) com uma thread de áudio de mentira: `pnpm test`.
import { readFileSync } from "node:fs";

const code = readFileSync(new URL("../src/lib/whatsapp/callWorklet.js", import.meta.url), "utf8");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);

class FakePort {
  onmessage = null;
  sent = [];
  postMessage(data) {
    this.sent.push(data);
  }
}
class AudioWorkletProcessor {
  port = new FakePort();
}

/** Carrega o módulo como na thread de áudio, numa taxa de placa. */
function load(sampleRate) {
  const made = {};
  new Function("AudioWorkletProcessor", "registerProcessor", "sampleRate", code)(
    AudioWorkletProcessor,
    (name, cls) => (made[name] = cls),
    sampleRate,
  );
  return made;
}

const BLOCK = 128;
/** Passa `total` amostras pelo microfone (`fill(i)` por amostra, canais iguais). */
function feedMic(mic, total, fill, channels = 1) {
  for (let at = 0; at < total; at += BLOCK) {
    const n = Math.min(BLOCK, total - at);
    const input = Array.from({ length: channels }, (_, c) => Float32Array.from({ length: n }, (_, i) => fill(at + i, c)));
    check(mic.process([input], [[new Float32Array(n)]]) === true, "o microfone segue vivo");
  }
}
const frames = (mic) => mic.port.sent.filter((d) => d instanceof ArrayBuffer).map((b) => new Int16Array(b));

{
  const { "papeo-mic": Mic, "papeo-speaker": Speaker } = load(48000);
  check(typeof Mic === "function" && typeof Speaker === "function", "os dois processadores registrados");

  // 48 kHz: 2880 amostras viram um bloco de 960 (60 ms a 16 kHz).
  const mic = new Mic();
  feedMic(mic, 2880 * 2 + 100, () => 0.5);
  const got = frames(mic);
  check(got.length === 2, `48 kHz: dois blocos (veio ${got.length})`);
  check(got.every((f) => f.length === 960), "blocos de 960 amostras");
  check(got.every((f) => f.every((v) => v === 16384)), "0,5 vira 16384");
  check(got.every((f) => f.buffer.byteLength === 1920), "1920 bytes por bloco (o que o backend aceita)");

  // Estéreo: os canais se misturam; acima de 1, corta.
  const both = new Mic();
  feedMic(both, 2880, (_, c) => (c === 0 ? 1 : 0), 2);
  check(frames(both)[0]?.every((v) => v === 16384), "estéreo vira a média dos canais");
  const loud = new Mic();
  feedMic(loud, 2880, () => 3);
  check(frames(loud)[0]?.every((v) => v === 32767), "som acima de 1 é cortado em 32767");
  const low = new Mic();
  feedMic(low, 2880, () => -3);
  check(frames(low)[0]?.every((v) => v === -32767), "som abaixo de -1 é cortado em -32767");

  // Mudo: os blocos seguem (a chamada não para), só com silêncio.
  const muted = new Mic();
  muted.port.onmessage({ data: { muted: true } });
  feedMic(muted, 2880, () => 0.8);
  check(frames(muted).length === 1 && frames(muted)[0].every((v) => v === 0), "mudo manda silêncio");
  muted.port.onmessage({ data: { muted: false } });
  feedMic(muted, 2880, () => 0.8);
  check(frames(muted)[1]?.every((v) => v !== 0), "desfeito o mudo, o som volta");
  muted.port.onmessage({ data: "lixo" });
  muted.port.onmessage({ data: null });
  check(muted.muted === false, "mensagens estranhas não mudam o mudo");

  // Sem entrada (microfone desligado pelo sistema): nada quebra.
  check(new Mic().process([[]], [[new Float32Array(BLOCK)]]) === true, "sem canais, segue");
  check(new Mic().process([], []) === true, "sem entrada, segue");

  // Um tom de 1 kHz passa quase inteiro pela média de cada janela.
  const tone = new Mic();
  feedMic(tone, 48000, (i) => 0.5 * Math.sin((2 * Math.PI * 1000 * i) / 48000));
  const peak = Math.max(...frames(tone).flatMap((f) => [...f])) / 32767;
  check(peak > 0.45 && peak <= 0.5, `tom de 1 kHz chega com ${peak.toFixed(3)} (esperado ~0,5)`);
  check(frames(tone).length === 16, `1 s a 48 kHz = 16 blocos inteiros (veio ${frames(tone).length})`);

  // Alto-falante: um bloco de 0,5 toca 0,5 depois da subida; vazio, silêncio.
  const sp = new Speaker();
  sp.port.onmessage({ data: new Int16Array(960).fill(16384).buffer });
  const out = new Float32Array(2880 + 600);
  for (let at = 0; at < out.length; at += BLOCK) {
    const o = [new Float32Array(BLOCK)];
    check(sp.process([], [o]) === true, "o alto-falante segue vivo");
    out.set(o[0].subarray(0, Math.min(BLOCK, out.length - at)), at);
  }
  check(Math.abs(out[1500] - 0.5) < 1e-6, "o meio do bloco toca 0,5");
  check(out.slice(-100).every((v) => v === 0), "sem som na fila, silêncio");
  check(out.every((v) => v >= 0 && v <= 0.5), "a subida e a descida ficam entre os valores");

  // Fila: no máximo 400 ms (6400 amostras); o mais velho sai.
  const q = new Speaker();
  for (let k = 0; k < 10; k++) q.port.onmessage({ data: new Int16Array(960).fill(k).buffer });
  check(q.size <= 6400 && q.queue.length === 6, `fila com ${q.queue.length} blocos e ${q.size} amostras`);
  check(q.queue[0][0] === 4 && q.queue[5][0] === 9, "saem os blocos mais velhos");
  // Bloco enorme sozinho fica (não dá para cortar o único).
  const big = new Speaker();
  big.port.onmessage({ data: new Int16Array(8000).buffer });
  check(big.queue.length === 1, "um bloco grande sozinho fica na fila");
  // Lixo não entra.
  const bad = new Speaker();
  bad.port.onmessage({ data: new ArrayBuffer(3) });
  bad.port.onmessage({ data: "x" });
  bad.port.onmessage({ data: { muted: true } });
  check(bad.queue.length === 0 && bad.size === 0, "bytes ímpares e mensagens estranhas ficam fora");
}

{
  // 44,1 kHz: a janela não é inteira; 1 s ainda dá 16000 amostras.
  const { "papeo-mic": Mic } = load(44100);
  const mic = new Mic();
  feedMic(mic, 44100, () => 0.25);
  const got = frames(mic);
  const total = got.length * 960 + mic.n;
  check(Math.abs(total - 16000) <= 1, `44,1 kHz: 1 s vira ${total} amostras (esperado 16000)`);
  check(got.every((f) => f.every((v) => v === 8192)), "44,1 kHz: valor constante preservado");
}

{
  // 8 kHz (fone Bluetooth no modo viva-voz): a placa manda menos de 16 kHz;
  // o microfone ainda entrega 16000 amostras por segundo (sem acelerar a voz).
  const { "papeo-mic": Mic, "papeo-speaker": Speaker } = load(8000);
  const mic = new Mic();
  feedMic(mic, 8000, () => 0.5);
  const total = frames(mic).length * 960 + mic.n;
  check(Math.abs(total - 16000) <= 1, `8 kHz: 1 s vira ${total} amostras (esperado 16000)`);
  check(frames(mic).every((f) => f.every((v) => v === 16384)), "8 kHz: valor constante preservado");
  const muted = new Mic();
  muted.port.onmessage({ data: { muted: true } });
  feedMic(muted, 8000, () => 0.5);
  check(frames(muted).length > 0 && frames(muted).every((f) => f.every((v) => v === 0)), "8 kHz: mudo manda silêncio");
  // O alto-falante a 8 kHz toca 1 s de som em 1 s (pula uma de cada duas).
  const sp = new Speaker();
  sp.port.onmessage({ data: new Int16Array(16000).fill(16384).buffer });
  const o = [new Float32Array(8000)];
  sp.process([], [o]);
  check(Math.abs(o[0][4000] - 0.5) < 1e-6 && sp.queue.length === 0 && sp.head !== null, "8 kHz: alto-falante consome no ritmo");
}

{
  // 32 kHz: o alto-falante interpola entre as amostras de 16 kHz.
  const { "papeo-speaker": Speaker } = load(32000);
  const sp = new Speaker();
  sp.port.onmessage({ data: Int16Array.from([0, 16384, 0, 16384]).buffer });
  const o = [new Float32Array(12)];
  sp.process([], [o]);
  const seq = [...o[0]];
  const want = [0, 0, 0, 0, 0, 0.25, 0.5, 0.25, 0, 0.25, 0.5, 0.25];
  check(
    seq.every((v, i) => Math.abs(v - want[i]) < 1e-6),
    `interpolação linear: ${seq.map((v) => v.toFixed(2)).join(" ")}`,
  );
  // Saída estéreo: os dois canais iguais.
  const st = new Speaker();
  st.port.onmessage({ data: new Int16Array(960).fill(-16384).buffer });
  const two = [new Float32Array(BLOCK), new Float32Array(BLOCK)];
  st.process([], [two]);
  check(two[0].every((v, i) => v === two[1][i]), "canais da saída iguais");
  check(two[0].some((v) => v < 0), "som negativo chega");
}

if (failures.length) {
  console.error("Falhas:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("call-worklet ok");
