import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import type { Plugin } from "vite";

const host = process.env.TAURI_DEV_HOST;

// Todo CSS gerado precisa ser carregado por alguém (o `index.html` ou a lista
// de dependências de um `import()`). Uma cadeia de ternários com `import()` em
// `src/main.ts` fazia o Vite anexar só o CSS do `App`, e as outras janelas
// abriam sem estilos no app instalado (o `pnpm dev` não mostra isso).
function cssReachable(): Plugin {
  return {
    name: "papeo-css-reachable",
    apply: "build",
    enforce: "post",
    writeBundle(_, bundle) {
      const files = Object.values(bundle);
      const loaders = files
        .map((f) => (f.type === "chunk" ? f.code : f.fileName.endsWith(".html") ? String(f.source) : ""))
        .join("\n");
      const lost = files
        .filter((f) => f.type === "asset" && f.fileName.endsWith(".css"))
        .map((f) => f.fileName)
        .filter((name) => !loaders.includes(name.split("/").pop()!));
      if (lost.length) this.error(`CSS que nenhuma janela carrega: ${lost.join(", ")}`);
    },
  };
}

export default defineConfig({
  plugins: [svelte(), cssReachable()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "es2022",
  },
});
