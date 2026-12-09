// Som das chamadas do WhatsApp (spec 53), na thread de áudio da janela.
// Sem `import`: carregado por `audioWorklet.addModule` (e pelo teste no
// Node, com `AudioWorkletProcessor` e `registerProcessor` falsos).
//
// - `papeo-mic`: mistura os canais, desce da taxa da placa para 16 kHz pela
//   média de cada janela (placa mais lenta: repete a amostra) e manda blocos
//   de 960 amostras `i16` (60 ms) pela porta; mudo manda silêncio (o
//   microfone nunca sai).
// - `papeo-speaker`: recebe blocos `i16` de 16 kHz pela porta e toca na
//   taxa da placa por interpolação linear; no máximo 400 ms na fila (o mais
//   velho sai); sem som na fila, silêncio.

const RATE = 16000;
const FRAME = 960;
const PLAY_MAX = 6400;

class PapeoMic extends AudioWorkletProcessor {
  constructor() {
    super();
    this.step = sampleRate / RATE;
    this.pos = 0;
    this.sum = 0;
    this.count = 0;
    this.last = 0;
    this.frame = new Int16Array(FRAME);
    this.n = 0;
    this.muted = false;
    this.port.onmessage = (e) => {
      if (e.data && typeof e.data.muted === "boolean") this.muted = e.data.muted;
    };
  }

  process(inputs) {
    const input = inputs[0];
    if (!input || input.length === 0) return true;
    const channels = input.length;
    const length = input[0].length;
    for (let i = 0; i < length; i++) {
      let v = 0;
      for (let c = 0; c < channels; c++) v += input[c][i];
      this.sum += v / channels;
      this.count++;
      this.pos += 1;
      // Placa abaixo de 16 kHz (fone Bluetooth no viva-voz): mais de uma
      // amostra por entrada, repetindo a última.
      while (this.pos >= this.step) {
        this.pos -= this.step;
        if (this.count) {
          this.last = this.sum / this.count;
          this.sum = 0;
          this.count = 0;
        }
        this.push(this.muted ? 0 : this.last);
      }
    }
    return true;
  }

  push(value) {
    let s = value;
    if (s > 1) s = 1;
    else if (s < -1) s = -1;
    this.frame[this.n++] = Math.round(s * 32767);
    if (this.n === FRAME) {
      const out = this.frame;
      this.port.postMessage(out.buffer, [out.buffer]);
      this.frame = new Int16Array(FRAME);
      this.n = 0;
    }
  }
}

class PapeoSpeaker extends AudioWorkletProcessor {
  constructor() {
    super();
    this.step = RATE / sampleRate;
    this.queue = [];
    this.size = 0;
    this.head = null;
    this.at = 0;
    this.frac = 0;
    this.cur = 0;
    this.next = 0;
    this.port.onmessage = (e) => {
      if (!(e.data instanceof ArrayBuffer) || e.data.byteLength % 2 !== 0) return;
      const block = new Int16Array(e.data);
      this.queue.push(block);
      this.size += block.length;
      while (this.size > PLAY_MAX && this.queue.length > 1) {
        this.size -= this.queue.shift().length;
      }
    };
  }

  /** Próxima amostra de 16 kHz da fila (silêncio se vazia). */
  pull() {
    while (!this.head || this.at >= this.head.length) {
      if (this.head) this.size -= this.head.length;
      this.head = this.queue.shift() || null;
      this.at = 0;
      if (!this.head) return 0;
    }
    return this.head[this.at++] / 32768;
  }

  process(_inputs, outputs) {
    const output = outputs[0];
    if (!output || output.length === 0) return true;
    const length = output[0].length;
    for (let i = 0; i < length; i++) {
      const v = this.cur + (this.next - this.cur) * this.frac;
      this.frac += this.step;
      while (this.frac >= 1) {
        this.frac -= 1;
        this.cur = this.next;
        this.next = this.pull();
      }
      for (let c = 0; c < output.length; c++) output[c][i] = v;
    }
    return true;
  }
}

registerProcessor("papeo-mic", PapeoMic);
registerProcessor("papeo-speaker", PapeoSpeaker);
