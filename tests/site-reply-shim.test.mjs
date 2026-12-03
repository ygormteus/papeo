// Resposta rápida no Slack e no Teams pelo script injetado (spec 43, R11,
// R12, R16). Os seletores deles ainda não foram medidos em conta real: o
// script sai com `SITE_REPLY_READY` desligado (conferido aqui) e o fluxo é
// testado com a chave ligada só neste teste. `pnpm test`.
import { readFileSync } from "node:fs";

const original = readFileSync(new URL("../src-tauri/src/notification_shim.js", import.meta.url), "utf8");
const failures = [];
const check = (ok, msg) => ok || failures.push(msg);

check(
  original.includes("const SITE_REPLY_READY = { slack: false, teams: false };"),
  "Slack e Teams saem desligados até a medição dos seletores",
);

// Página falsa mínima: seletores → elementos.
function page(hostname, source) {
  const dom = {};
  const all = {};
  const calls = [];
  const composer = { isContentEditable: true, innerText: "", focus() {}, closest: () => null };
  const g = {
    location: { hostname, pathname: "/client", hash: "" },
    document: {
      readyState: "complete",
      visibilityState: "visible",
      activeElement: null,
      head: { hasAttribute: () => false },
      querySelector: (sel) => dom[sel] ?? null,
      querySelectorAll: (sel) => all[sel] ?? (dom[sel] ? [dom[sel]] : []),
      execCommand: (cmd, _ui, text) => {
        if (cmd === "insertText") composer.innerText += text;
        if (cmd === "insertLineBreak") composer.innerText += "\n";
        if (cmd === "delete") composer.innerText = "";
      },
      addEventListener: () => {},
    },
  };
  const win = {
    __TAURI_INTERNALS__: { invoke: (cmd, args) => (calls.push([cmd, args]), Promise.resolve()) },
    setInterval: () => 0,
    addEventListener: () => {},
    open: () => null,
    ServiceWorkerRegistration: class {},
    MouseEvent: class {
      constructor(type) {
        this.type = type;
      }
    },
    KeyboardEvent: class {
      constructor(type, init) {
        Object.assign(this, init, { type });
      }
    },
    Event: class {},
    HTMLInputElement: class {},
    HTMLMediaElement: class {
      play() {
        return Promise.resolve();
      }
    },
    navigator: { permissions: { query: async () => ({ state: "prompt" }) }, mediaDevices: {} },
    Promise,
    setTimeout,
    clearTimeout,
    Date,
    JSON,
    Object,
    Map,
    Set,
    String,
    Number,
    Boolean,
    Math,
    Array,
    Error,
  };
  win.window = win;
  win.globalThis = win;
  win.self = win;
  const run = new Function(
    "window",
    "globalThis",
    "self",
    "location",
    "document",
    "navigator",
    "MouseEvent",
    "KeyboardEvent",
    "Event",
    "HTMLInputElement",
    "HTMLMediaElement",
    "ServiceWorkerRegistration",
    "Notification",
    source,
  );
  run(
    win,
    win,
    win,
    g.location,
    g.document,
    win.navigator,
    win.MouseEvent,
    win.KeyboardEvent,
    win.Event,
    win.HTMLInputElement,
    win.HTMLMediaElement,
    win.ServiceWorkerRegistration,
    undefined,
  );
  return { win, dom, all, calls, composer, doc: g.document };
}

const result = async (win, id) => {
  for (let i = 0; i < 60; i++) {
    const s = win.__papeoReplyStatus(id);
    if (s !== "pending") return s;
    await new Promise((r) => setTimeout(r, 50));
  }
  return "timeout";
};

// Desligado (como sai): nada é escrito no Slack.
{
  const p = page("app.slack.com", original);
  p.win.__papeoReply(1, "geral", "Oi");
  check((await result(p.win, 1)) === "unsupported", "Slack desligado não responde");
  check(p.composer.innerText === "", "desligado não escreve");
}

const enabled = original.replace(
  "const SITE_REPLY_READY = { slack: false, teams: false };",
  "const SITE_REPLY_READY = { slack: true, teams: true };",
);

for (const host of ["app.slack.com", "teams.microsoft.com", "teams.live.com", "teams.cloud.microsoft"]) {
  const slack = host === "app.slack.com";
  const p = page(host, enabled);
  const header = slack ? '[data-qa="channel_name"], .p-view_header__channel_title' : '[data-tid="chat-header-title"], [data-tid="chat-title"]';
  const composerSel = slack
    ? '.p-workspace__primary_view [data-qa="message_input"] [contenteditable="true"]'
    : '[data-tid="ckeditor"][contenteditable="true"]:not([data-tid*="reply"])';
  const sendSel = slack ? '.p-workspace__primary_view [data-qa="texty_send_button"]' : '[data-tid="newMessageCommands-send"]';
  const titles = slack
    ? '[data-qa="channel_sidebar_name_button"] .p-channel_sidebar__name, [data-qa="channel_sidebar"] .p-channel_sidebar__name'
    : '[data-tid="chat-list-item-title"], [data-tid="simple-collab-dnd-rail"] [data-tid*="title"]';
  let headerName = "geral";
  p.all[header] = [{ getAttribute: () => null, get textContent() { return headerName; } }];
  p.all[titles] = [{ getAttribute: () => null, textContent: "geral", dispatchEvent: () => {} }];
  p.dom[composerSel] = p.composer;
  const send = { closest: () => send, dispatchEvent: (e) => e.type === "click" && (p.composer.innerText = "") };
  p.dom[sendSel] = send;

  // R11: conversa certa no cabeçalho, escreve no campo e envia.
  p.win.__papeoReply(1, "geral", "Oi\nTudo bem?");
  check((await result(p.win, 1)) === "ok", `${host}: resposta enviada`);
  // R12: rascunho no campo.
  p.composer.innerText = "meu rascunho";
  p.win.__papeoReply(2, "geral", "Oi");
  check((await result(p.win, 2)) === "draft", `${host}: não escreve por cima de rascunho`);
  check(p.composer.innerText === "meu rascunho", `${host}: rascunho intacto`);
  p.composer.innerText = "";
  // R12: campo dentro do painel de fio (thread).
  p.composer.closest = () => ({});
  p.win.__papeoReply(3, "geral", "Oi");
  check((await result(p.win, 3)) === "thread", `${host}: campo de fio recusado`);
  check(p.composer.innerText === "", `${host}: fio não recebe texto`);
  p.composer.closest = () => null;
  // R12: nome repetido na lista.
  p.all[titles].push({ getAttribute: () => null, textContent: "geral", dispatchEvent: () => {} });
  p.win.__papeoReply(4, "geral", "Oi");
  check((await result(p.win, 4)) === "ambiguous", `${host}: nome repetido`);
  p.all[titles].pop();
  // R12: o cabeçalho não mostra a conversa pedida (e ela não abre).
  headerName = "outra";
  p.win.__papeoReply(5, "geral", "Oi", 1500);
  const wrong = await result(p.win, 5);
  check(wrong === "chat" || wrong === "timeout", `${host}: cabeçalho diferente não envia (${wrong})`);
  check(p.composer.innerText === "", `${host}: nada escrito com outro cabeçalho`);
}

// Outro domínio (R16): nem com a chave ligada o script responde.
{
  const p = page("evil.example.com", enabled);
  p.win.__papeoReply(1, "geral", "Oi");
  check((await result(p.win, 1)) === "unsupported", "outro domínio não responde");
}

if (failures.length) {
  console.error("site-reply-shim:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("site-reply-shim: ok");
process.exit(0);
