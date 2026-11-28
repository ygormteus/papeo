// Testa a suspensão do áudio parado no script injetado (spec 12, R8): `pnpm test`.
import { readFileSync } from "node:fs";

const source = readFileSync(new URL("../src-tauri/src/notification_shim.js", import.meta.url), "utf8");

// Relógio manual: só os temporizadores de 5 s (`AUDIO_IDLE`) importam aqui.
const pending = new Map();
let nextId = 1;
globalThis.window = globalThis;
window.setTimeout = (fn, ms) => {
  const id = nextId++;
  pending.set(id, { fn, ms });
  return id;
};
window.clearTimeout = (id) => pending.delete(id);
window.setInterval = () => 0;
const fire = () => {
  const due = [...pending].filter(([, t]) => t.ms === 5000);
  for (const [id, t] of due) {
    pending.delete(id);
    t.fn();
  }
};
window.addEventListener = () => {};
globalThis.location = { hostname: "example.com" };
globalThis.document = {
  visibilityState: "visible",
  readyState: "complete",
  querySelector: () => null,
  querySelectorAll: () => [],
  addEventListener: (type, fn) => (docListeners[type] ??= []).push(fn),
};
const docListeners = {};
const setVisibility = (state) => {
  document.visibilityState = state;
  for (const fn of docListeners.visibilitychange ?? []) fn();
};
Object.defineProperty(globalThis, "navigator", { value: { userAgent: "Safari" }, configurable: true });

class Emitter {
  constructor() {
    this.handlers = {};
  }
  addEventListener(type, fn) {
    (this.handlers[type] ??= []).push(fn);
  }
  emit(type) {
    for (const fn of this.handlers[type] ?? []) fn();
  }
}
// Imitação do Web Audio do WebKit. `suspend` muda o estado só depois (como
// no navegador), a menos que `syncSuspend` esteja ligado.
let syncSuspend = true;
let quickResume = false;
class BaseAudioContext extends Emitter {
  constructor() {
    super();
    this.state = "running";
    this.calls = [];
  }
  setState(state) {
    this.state = state;
    this.emit("statechange");
  }
  createScriptProcessor() {
    return {};
  }
}
// Os `createMedia*` ficam só no `AudioContext`, como na especificação.
class AudioContext extends BaseAudioContext {
  suspend() {
    this.calls.push("suspend");
    if (syncSuspend) {
      this.setState("suspended");
      return Promise.resolve();
    }
    return Promise.resolve().then(() => this.setState("suspended"));
  }
  resume() {
    this.calls.push("resume");
    // `quickResume`: rodando, resolve na hora sem nada mudar (a suspensão
    // em curso termina depois). Senão, entra na fila depois dela.
    if (quickResume && this.state === "running") return Promise.resolve();
    return Promise.resolve()
      .then(() => {})
      .then(() => this.setState("running"));
  }
  createMediaStreamSource(stream) {
    return new MediaStreamAudioSourceNode(this, { mediaStream: stream });
  }
  createMediaElementSource(el) {
    return { mediaElement: el };
  }
  createMediaStreamDestination() {
    return { stream: { getTracks: () => [{ readyState: "live" }] } };
  }
}
class OfflineAudioContext extends BaseAudioContext {}
class AudioScheduledSourceNode extends Emitter {
  constructor(ctx) {
    super();
    this.context = ctx;
  }
  start() {
    this.started = true;
  }
}
// Tem o próprio `start`, como no navegador.
class AudioBufferSourceNode extends AudioScheduledSourceNode {
  start() {
    this.started = "buffer";
  }
}
class AudioWorkletNode {
  constructor(ctx) {
    this.context = ctx;
  }
}
class MediaStreamAudioSourceNode {
  constructor(ctx, { mediaStream }) {
    this.context = ctx;
    this.mediaStream = mediaStream;
  }
}
const RealStreamNode = MediaStreamAudioSourceNode;
Object.assign(window, {
  BaseAudioContext,
  AudioContext,
  webkitAudioContext: AudioContext,
  OfflineAudioContext,
  AudioScheduledSourceNode,
  AudioBufferSourceNode,
  AudioWorkletNode,
  MediaStreamAudioSourceNode,
});

eval(source);

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const flush = async () => {
  for (let i = 0; i < 5; i++) await new Promise((r) => setImmediate(r));
};

// Contexto parado: suspenso depois de 5 s.
const idle = new window.AudioContext();
check(idle instanceof AudioContext, "contexto embrulhado continua AudioContext");
check(window.webkitAudioContext === window.AudioContext, "prefixo do WebKit também embrulhado");
check(Object.getPrototypeOf(idle) === AudioContext.prototype, "protótipo do contexto é o do navegador");
fire();
await flush();
check(idle.state === "suspended", "contexto parado é suspenso");

// Próximo som: religa, e só suspende de novo 5 s depois de acabar.
const beep = new AudioScheduledSourceNode(idle);
beep.start();
await flush();
check(idle.state === "running" && beep.started, "som novo religa o contexto");
fire();
await flush();
check(idle.state === "running", "não suspende com som tocando");
beep.emit("ended");
fire();
await flush();
check(idle.state === "suspended", "suspende depois que o som acaba");

// O site suspendeu: o Papeo não religa no próximo som.
const paused = new window.AudioContext();
paused.suspend();
const late = new AudioScheduledSourceNode(paused);
late.start();
await flush();
check(paused.state === "suspended", "contexto suspenso pelo site fica suspenso");
check(!paused.calls.includes("resume"), "não religa o que o site suspendeu");

// Processamento próprio (chamada, limpeza de voz): nunca suspende.
const call = new window.AudioContext();
new window.AudioWorkletNode(call);
fire();
await flush();
check(call.state === "running", "AudioWorklet mantém o contexto");
const legacy = new window.AudioContext();
legacy.createScriptProcessor();
fire();
await flush();
check(legacy.state === "running", "ScriptProcessor mantém o contexto");

// Microfone vivo: mantém; parado: suspende.
const micTrack = { readyState: "live" };
const mic = new window.AudioContext();
mic.createMediaStreamSource({ getTracks: () => [micTrack] });
fire();
await flush();
check(mic.state === "running", "microfone vivo mantém o contexto");
micTrack.readyState = "ended";
fire();
await flush();
check(mic.state === "suspended", "microfone parado libera o contexto");

// Elemento de mídia: tocando mantém; pausado suspende; play religa.
const el = new Emitter();
el.paused = false;
el.ended = false;
const player = new window.AudioContext();
player.createMediaElementSource(el);
fire();
await flush();
check(player.state === "running", "mídia tocando mantém o contexto");
el.paused = true;
el.emit("pause");
fire();
await flush();
check(player.state === "suspended", "mídia pausada libera o contexto");
el.paused = false;
el.emit("play");
await flush();
check(player.state === "running", "mídia voltando a tocar religa o contexto");

// Som de arquivo (`AudioBufferSourceNode`, com `start` próprio) religa.
const ding = new window.AudioContext();
fire();
await flush();
check(ding.state === "suspended", "contexto do toque suspenso");
const buffer = new window.AudioBufferSourceNode(ding);
buffer.start();
await flush();
check(ding.state === "running" && buffer.started === "buffer", "AudioBufferSourceNode religa o contexto");

// Som pedido enquanto a suspensão ainda termina: acaba rodando.
syncSuspend = false;
const race = new window.AudioContext();
fire();
new AudioScheduledSourceNode(race).start();
await flush();
check(race.state === "running", "som durante a suspensão religa o contexto");
quickResume = true;
const quick = new window.AudioContext();
fire();
new AudioScheduledSourceNode(quick).start();
await flush();
check(quick.state === "running", "resume imediato durante a suspensão ainda religa");
quickResume = false;
syncSuspend = true;

// Nó criado pelo método continua instância da classe do navegador.
const streamNode = new window.AudioContext().createMediaStreamSource({ getTracks: () => [] });
check(streamNode instanceof window.MediaStreamAudioSourceNode, "instanceof do nó criado pelo método");
check(window.MediaStreamAudioSourceNode.prototype === RealStreamNode.prototype, "protótipo do nó é o do navegador");

// Limpeza de voz: marcada ao criar, não é suspensa enquanto o microfone abre.
const voice = new window.AudioContext();
window.__papeoAudioKeep(voice);
fire();
await flush();
check(voice.state === "running", "contexto da limpeza de voz não é suspenso");

// Fora de vista (conta oculta, temporizadores congelados): suspende já.
const shown = new window.AudioContext();
setVisibility("hidden");
await flush();
check(shown.state === "suspended", "página oculta suspende na hora");
const born = new window.AudioContext();
await flush();
check(born.state === "suspended", "contexto criado oculto é suspenso na hora");
const ring = new AudioScheduledSourceNode(born);
ring.start();
await flush();
check(born.state === "running", "som com a página oculta religa");
ring.emit("ended");
await flush();
check(born.state === "suspended", "oculta, suspende assim que o som acaba");
const busyHidden = new window.AudioContext();
new window.AudioWorkletNode(busyHidden);
setVisibility("visible");
setVisibility("hidden");
await flush();
check(busyHidden.state === "running", "oculta, não suspende processamento próprio");
setVisibility("visible");

// Contexto offline não é tocado.
const offline = new OfflineAudioContext();
new AudioScheduledSourceNode(offline).start();
check(offline.state === "running" && offline.calls.length === 0, "OfflineAudioContext fica de fora");

if (failures.length) {
  console.error("FALHOU:", failures.join("; "));
  process.exit(1);
}
console.log("áudio parado ok");
process.exit(0);
