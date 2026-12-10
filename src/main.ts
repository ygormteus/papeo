import { mount } from "svelte";
import "./app.css";
import { i18nReady, setLang } from "./lib/i18n.svelte";

if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
  const { installDevMock } = await import("./lib/devMock");
  installDevMock();
}

// A mini janela da barra de menus/bandeja usa a mesma interface
// (`src-tauri/src/popover.rs`); `#popover` abre ela no navegador (pnpm dev).
const view = (window as { __PAPEO_VIEW?: string }).__PAPEO_VIEW;
// A barra da prévia de links também (`src-tauri/src/preview.rs`); `#preview` no navegador.
const popover = view === "popover" || location.hash === "#popover";
const preview = view === "preview" || location.hash === "#preview";
// E a barra da visualização de anexos (`src-tauri/src/attachment.rs`); `#attachment`.
const attachment = view === "attachment" || location.hash === "#attachment";
// Barras de prévia e de anexo não recebem o estado: o backend troca o idioma
// delas por aqui (`lang::set_script`, spec 20).
(window as { __papeoSetLang?: typeof setLang }).__papeoSetLang = setLang;

// E o leitor de uma conta em janela separada (`src-tauri/src/detach.rs`, spec 32).
const reader = view === "reader";
// E o editor de e-mail em janela própria (`src-tauri/src/compose_window.rs`, spec 38); `#compose`.
const compose = view === "compose" || location.hash === "#compose";
// E uma mensagem de e-mail em janela própria (`src-tauri/src/mail_view.rs`, spec 55); `#mailview`.
const mailview = view === "mailview" || location.hash === "#mailview";

// E a janela de uma planilha (`src-tauri/src/sheets.rs`, spec 35); `#sheet` no navegador.
const sheet = view === "sheet" || location.hash === "#sheet";
// E a camada da tela Documentos, que aceita soltar arquivos (`src-tauri/src/docs.rs`).
const pdf = view === "pdf" || location.hash === "#pdf";
const documents = view === "documents";
// E a janela de um documento de texto (`src-tauri/src/writer.rs`, spec 50); `#writer`.
const writer = view === "writer" || location.hash === "#writer";

// Cada janela baixa só o código da própria tela (spec 39): a mini janela e as
// barras de prévia e de anexo não carregam o app inteiro. Um `import()` por
// carregador, numa tabela: numa cadeia de ternários com `import()` o Vite 8
// anexa o CSS de um ramo só (o do `App`), e as outras janelas abriam sem os
// estilos próprios.
const screens = {
  popover: () => import("./lib/Popover.svelte"),
  preview: () => import("./lib/PreviewBar.svelte"),
  attachment: () => import("./lib/AttachmentBar.svelte"),
  reader: () => import("./lib/DetachedReader.svelte"),
  compose: () => import("./lib/ComposeWindow.svelte"),
  mailview: () => import("./lib/MailWindow.svelte"),
  pdf: () => import("./lib/Pdf.svelte"),
  sheet: () => import("./lib/Sheet.svelte"),
  writer: () => import("./lib/Writer.svelte"),
  documents: () => import("./lib/Documents.svelte"),
  app: () => import("./App.svelte"),
};
const screen: keyof typeof screens = popover
  ? "popover"
  : preview
    ? "preview"
    : attachment
      ? "attachment"
      : reader
        ? "reader"
        : compose
          ? "compose"
          : mailview
            ? "mailview"
            : pdf
              ? "pdf"
              : sheet
                ? "sheet"
                : writer
                  ? "writer"
                  : documents
                    ? "documents"
                    : "app";
const { default: Root } = await screens[screen]();

await i18nReady;
const app = mount(Root, { target: document.getElementById("app")! });

export default app;
