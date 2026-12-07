// Cada comando que uma interface chama precisa estar liberado na capability
// dela (src-tauri/capabilities/), senão falha só no app: "not allowed by ACL".
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, posix } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const read = (p) => readFileSync(join(root, p), "utf8");

// `api.nome` → comando, a partir de src/lib/api.ts.
// `sheetApi` (planilhas), `pdfApi` (leitor de PDF) e `writerApi` (documentos)
// têm nomes próprios (`meta`, `close`…): entram como `sheet.nome`, `pdf.nome` e
// `writer.nome`. Nessa ordem no arquivo.
const [api, afterApi = ""] = read("src/lib/api.ts").split("export const sheetApi");
const [sheetPart, afterSheet = ""] = afterApi.split("export const pdfApi");
const [pdfPart, writerPart = ""] = afterSheet.split("export const writerApi");
const commandsOf = (text) => {
  const map = new Map();
  // Cada entrada vai do seu nome até o próximo; o comando é o primeiro invoke.
  for (const entry of text.split(/\n {2}(?=\w+: )/)) {
    const name = entry.match(/^(\w+): /)?.[1];
    const cmd = entry.match(/invoke<[\s\S]*?>\(\s*"([a-z_:|]+)"/)?.[1];
    if (name && cmd && !map.has(name)) map.set(name, cmd);
  }
  return map;
};
const commandOf = commandsOf(api);
for (const [name, cmd] of commandsOf(sheetPart)) commandOf.set(`sheet.${name}`, cmd);
for (const [name, cmd] of commandsOf(pdfPart)) commandOf.set(`pdf.${name}`, cmd);
for (const [name, cmd] of commandsOf(writerPart)) commandOf.set(`writer.${name}`, cmd);

const files = (dir) =>
  readdirSync(join(root, dir)).flatMap((f) => {
    // Sempre com "/": é como os caminhos aparecem abaixo (também no Windows).
    const p = posix.join(dir, f);
    return statSync(join(root, p)).isDirectory() ? files(p) : /\.(svelte|ts)$/.test(f) ? [p] : [];
  });
const used = (paths) => {
  const names = new Set();
  for (const p of paths) {
    const text = read(p);
    for (const m of text.matchAll(/\b(?:api|syncApi)\.(\w+)\b/g)) names.add(m[1]);
    for (const m of text.matchAll(/\bsheetApi\.(\w+)\b/g)) names.add(`sheet.${m[1]}`);
    for (const m of text.matchAll(/\bpdfApi\.(\w+)\b/g)) names.add(`pdf.${m[1]}`);
    for (const m of text.matchAll(/\bwriterApi\.(\w+)\b/g)) names.add(`writer.${m[1]}`);
  }
  return names;
};
const allowed = (cap) => new Set(JSON.parse(read(`src-tauri/capabilities/${cap}.json`)).permissions);

// Cada interface: arquivos que montam só ela; o resto é a janela principal.
const own = {
  popover: ["src/lib/Popover.svelte"],
  preview: ["src/lib/PreviewBar.svelte"],
  attachment: ["src/lib/AttachmentBar.svelte"],
  sheets: ["src/lib/Sheet.svelte", ...files("src/lib/sheet"), "src/lib/files/CloudSaveBar.svelte"],
  pdf: ["src/lib/Pdf.svelte", ...files("src/lib/pdf"), "src/lib/files/CloudSaveBar.svelte"],
  writer: ["src/lib/Writer.svelte", ...files("src/lib/writer"), "src/lib/files/CloudSaveBar.svelte"],
};
const skip = new Set(["src/lib/api.ts", "src/lib/devMock.ts", ...Object.values(own).flat()]);
const views = {
  default: [...files("src"), "src/App.svelte"].filter((p) => !skip.has(p)),
  popover: [...own.popover, "src/lib/RecentChats.svelte"],
  preview: own.preview,
  attachment: own.attachment,
  sheets: own.sheets,
  pdf: own.pdf,
  writer: own.writer,
  // Camada da tela Documentos (a mesma página também roda na interface).
  docs: ["src/lib/Documents.svelte", "src/lib/RecentDocs.svelte", "src/lib/files/CloudBrowser.svelte"],
};

const failures = [];
for (const [cap, paths] of Object.entries(views)) {
  const perms = allowed(cap);
  for (const name of used(paths)) {
    const cmd = commandOf.get(name);
    if (!cmd) failures.push(`${cap}: api.${name} sem comando conhecido em api.ts`);
    else if (cmd.startsWith("plugin:")) {
      // "plugin:opener|open_url" → permissão do plugin ("opener:...").
      const plugin = cmd.slice("plugin:".length).split("|")[0];
      if (![...perms].some((p) => p.startsWith(`${plugin}:`))) failures.push(`${cap}: ${cmd} (api.${name})`);
    } else if (!perms.has(`allow-${cmd.replaceAll("_", "-")}`)) failures.push(`${cap}: ${cmd} (api.${name})`);
  }
}

if (failures.length) {
  console.error("FALTA PERMISSÃO:", failures.join("; "));
  process.exit(1);
}
console.log("permissões ok");
