// pnpm perf:ui — política da fila e dependências reais do build de produção.
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { build } from "vite";
import { needsReader, readerKind } from "../src/lib/readerKind.ts";
import { lazy, onLazyError, preloadWhenIdle } from "../src/lib/lazy.svelte.ts";

const mail = { kind: "gmail", reader: true, inMode: true };
assert.equal(needsReader([], "mail"), false);
for (const change of [{ reader: false }, { inMode: false }, { detached: true }]) {
  assert.equal(needsReader([{ ...mail, ...change }], "mail"), false);
}
for (const [kind, type] of Object.entries({
  nextcloud: "talk", whatsapp: "whatsapp", gmail: "mail", email: "mail", outlook: "mail",
})) {
  assert.equal(readerKind(kind), type);
  for (const reader of ["mail", "whatsapp", "talk"]) {
    assert.equal(needsReader([{ ...mail, kind }], reader), reader === type);
  }
}

// A fila é testada sem montar componentes. O Node executa o TypeScript sem
// o compilador Svelte e cada passo ocioso é disparado explicitamente.
const idle = [];
globalThis.$state = (v) => v;
globalThis.window = globalThis;
globalThis.requestIdleCallback = (fn) => idle.push(fn);
const seen = [];
let accounts = [];
const add = (name, when) => lazy(async () => {
  seen.push(name);
  return { default: name };
}, when);
const skipped = add("talk", () => needsReader(accounts, "talk"));
add("mail", () => needsReader(accounts, "mail"));
const history = add("history", false);
add("settings");
preloadWhenIdle();
accounts = [mail];
for (let i = 0; i < 3; i++) {
  idle.shift()();
  await new Promise((done) => setImmediate(done));
}
assert.deepEqual(seen, ["mail", "settings"]);
await Promise.all([skipped.load(), skipped.load(), history.load()]);
assert.deepEqual(seen, ["mail", "settings", "talk", "history"]);
assert.equal(skipped.component, "talk");
let errors = 0;
let attempts = 0;
onLazyError(() => errors++);
const retry = lazy(async () => {
  if (++attempts === 1) throw new Error("falha simulada");
  return { default: "ok" };
}, false);
const log = console.error;
try {
  console.error = () => {};
  await retry.load();
} finally {
  console.error = log;
}
await retry.load();
assert.equal(errors, 1);
assert.equal(retry.component, "ok");
delete globalThis.window;
delete globalThis.requestIdleCallback;
delete globalThis.$state;

const { output } = await build({ build: { write: false }, logLevel: "error" });
const chunks = output.filter((f) => f.type === "chunk");
const byFile = new Map(chunks.map((f) => [f.fileName, f]));
const entry = chunks.find((f) => f.isEntry);
const screen = (name) => {
  const chunk = chunks.find((f) => f.isDynamicEntry && f.name === name);
  assert.ok(chunk, `Falta o carregador separado de ${name}`);
  return chunk;
};
function initial(...names) {
  const files = new Set([entry, ...names.map(screen)]);
  for (const file of files) {
    for (const dependency of file.imports) files.add(byFile.get(dependency));
  }
  const sources = [...files].flatMap((f) => Object.keys(f.modules));
  const bytes = [...files].reduce((total, f) => total + Buffer.byteLength(f.code), 0);
  console.log(`${names.join(" + ")} — ${bytes} bytes de JS`);
  return sources;
}
const readers = ["MailReader", "TalkReader", "WhatsAppReader"];
function check(sources, expected) {
  const loaded = readers.filter((name) => sources.some((s) => s.endsWith(`/${name}.svelte`)));
  assert.deepEqual(loaded, expected);
  assert.ok(!sources.some((s) => s.includes("/release-notes/")), "histórico antecipado");
}
for (const name of ["App", "Popover", "Settings", "DetachedReader"]) check(initial(name), []);
for (const name of readers) check(initial("DetachedReader", name), [name]);
const idleSources = initial("App", "AddServiceDialog", "Tasks", "Documents", "CustomizeDialog", "MailDialog", "DiagnosticDialog");
check(idleSources, []);
for (const screen of ["CloudFiles", "Settings", "CommandPalette", "Hub", "SocialDialog"]) {
  assert.ok(!idleSources.some((s) => s.endsWith("/" + screen + ".svelte")));
  assert.ok(readFileSync("src/App.svelte", "utf8").includes(screen + '.svelte"), false)'));
}
check(initial("App", ...readers), readers);
assert.ok(initial("WhatsNew").some((s) => s.includes("/release-notes/")));

// Exercita o glob transformado pelo Vite, inclusive a tradução ausente.
const [notesBuild] = await build({
  configFile: false, logLevel: "error",
  build: { write: false, lib: { entry: "src/lib/bundledNotes.ts", formats: ["es"] } },
});
const js = Buffer.from(notesBuild.output[0].code).toString("base64");
const { notesHistory } = await import(`data:text/javascript;base64,${js}`);
const versions = readdirSync("release-notes").filter((n) => n.endsWith(".md"))
  .map((n) => n.slice(0, -3)).sort((a, b) => b.localeCompare(a, "en", { numeric: true }));
for (const lang of ["pt", "en"]) {
  const notes = notesHistory(versions[0], lang);
  assert.deepEqual(notes.map((n) => n.version), versions);
  for (const { version, notes: body } of notes) {
    const en = `release-notes/en/${version}.md`;
    const file = lang === "en" && existsSync(en) ? en : `release-notes/${version}.md`;
    assert.equal(body.replaceAll("\r", ""), readFileSync(file, "utf8").replaceAll("\r", ""));
  }
  assert.deepEqual(notesHistory("0.0.0", lang), []);
  assert.ok(!notesHistory("0.9.1", lang).some((n) => n.version === "0.10.0"));
  console.log(`Histórico (${lang}) — ${notes.length} versões`);
}
