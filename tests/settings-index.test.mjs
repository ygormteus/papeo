// Confere o índice da busca nas Configurações (`src/lib/settingsIndex.ts`):
// cada rótulo precisa existir na tela, senão a busca leva a uma linha que
// sumiu. `pnpm test`.
import { readdirSync, readFileSync } from "node:fs";

const { SETTINGS_INDEX, searchSettings } = await import("../src/lib/settingsIndex.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);

const sectionDir = new URL("../src/lib/settings/", import.meta.url);
const files = [
  ...["Settings", "SyncSettings", "QuickReplies"].map((f) => new URL(`../src/lib/${f}.svelte`, import.meta.url)),
  ...readdirSync(sectionDir)
    .filter((f) => f.endsWith(".svelte"))
    .map((f) => new URL(f, sectionDir)),
];
const source = files.map((f) => readFileSync(f, "utf8")).join("\n");

for (const e of SETTINGS_INDEX) {
  // Texto puro ou `{t("Rótulo")}` (interface traduzida).
  const text = (l) => `(?:${l}|\\{t\\("${l}"\\)\\})`;
  const asLabel = new RegExp(`<span class="label">${text(e.label)}</span>`).test(source);
  const asHeading = new RegExp(`<h2[^>]*>(?:<[^>]+/>)?\\s*${text(e.label)}</h2>`).test(source);
  check(asLabel || asHeading, `rótulo não encontrado na tela: "${e.label}"`);
}

check(searchSettings("escuro")[0]?.label === "Tema", "escuro → Tema");
check(searchSettings("senha")[0]?.label === "Bloquear o Papeo", "senha → Bloquear o Papeo");
check(searchSettings("NOTIFICAÇÃO").length > 0, "busca sem acento e maiúsculas");
check(searchSettings("bandeja")[0]?.label === "Começar escondido na bandeja", "bandeja → rótulo primeiro");
// Busca pelo texto traduzido (tradutor falso).
const fake = (pt) => (pt === "Tema" ? "Theme" : pt);
check(searchSettings("theme", 5, fake)[0]?.label === "Tema", "busca pelo rótulo traduzido");
check(searchSettings("language")[0]?.label === "Idioma", "language → Idioma");
check(searchSettings("").length === 0, "busca vazia não lista nada");
check(searchSettings("xyzzy").length === 0, "sem resultado");

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("índice das configurações ok");
