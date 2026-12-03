<script lang="ts">
  import {
    Circle,
    Eraser,
    Highlighter,
    LetterText,
    Minus,
    MousePointer2,
    MoveUpRight,
    PenLine,
    Redo2,
    Save,
    Signature,
    Square,
    StickyNote,
    Strikethrough,
    TextCursorInput,
    Trash2,
    Type,
    Underline,
    Undo2,
    Waves,
  } from "@lucide/svelte";
  import type { Component } from "svelte";
  import { t, tk } from "../i18n.svelte";
  import type { PdfEdit, PdfProtection, PdfRgb } from "../api";
  import { PERM_REASON, can, toolPerm } from "./protection";
  import { sameColor, toHex } from "./annot";
  import { PALETTE, SIZES, WHITE, WIDTHS, isMarkup, type PdfEditor, type Tool } from "./editor.svelte";

  // Ferramentas do modo de edição (spec 37 R1, R9–R11, R33): todas com rótulo
  // e alcançáveis por Tab; a cor vale para a ferramenta escolhida ou, com uma
  // anotação selecionada, troca a cor dela.
  let { editor, edit, form, protection, onsave, onflatten, onsign, onremove, onrecolor }: {
    editor: PdfEditor;
    /** Proteção do PDF (spec 46 R8): ferramenta que o `/P` não deixa fica
     *  desativada, com o motivo. */
    protection: PdfProtection | null;
    edit: PdfEdit;
    /** Documento com formulário: oferece "Salvar como achatado…" (R16). */
    form: boolean;
    onsave: () => void;
    onflatten: () => void;
    /** Abre o diálogo de assinatura (R17). */
    onsign: () => void;
    onremove: () => void;
    onrecolor: (c: PdfRgb) => void;
  } = $props();

  const TOOLS: { id: Tool; label: string; icon: Component }[][] = [
    [{ id: "select", label: tk("Selecionar"), icon: MousePointer2 }],
    [
      { id: "highlight", label: tk("Destacar"), icon: Highlighter },
      { id: "underline", label: tk("Sublinhar"), icon: Underline },
      { id: "strikeOut", label: tk("Riscar"), icon: Strikethrough },
      { id: "squiggly", label: tk("Ondulado"), icon: Waves },
    ],
    [
      { id: "note", label: tk("Nota"), icon: StickyNote },
      { id: "textBox", label: tk("Caixa de texto"), icon: Type },
      { id: "text", label: tk("Texto na página"), icon: LetterText },
      { id: "retext", label: tk("Editar texto"), icon: TextCursorInput },
      { id: "erase", label: tk("Apagar área"), icon: Eraser },
    ],
    [
      { id: "ink", label: tk("Desenho à mão livre"), icon: PenLine },
      { id: "rectangle", label: tk("Retângulo"), icon: Square },
      { id: "ellipse", label: tk("Elipse"), icon: Circle },
      { id: "line", label: tk("Linha"), icon: Minus },
      { id: "arrow", label: tk("Seta"), icon: MoveUpRight },
    ],
  ];
  const COLOR_NAMES = [
    tk("Amarelo"),
    tk("Verde"),
    tk("Azul-claro"),
    tk("Rosa"),
    tk("Vermelho"),
    tk("Azul"),
    tk("Preto"),
  ];

  // Apagar área começa em branco (a cor do papel, na maioria).
  const swatches = $derived(
    editor.tool === "erase"
      ? [{ c: WHITE, name: tk("Branco") }, ...PALETTE.map((c, i) => ({ c, name: COLOR_NAMES[i] }))]
      : PALETTE.map((c, i) => ({ c, name: COLOR_NAMES[i] })),
  );
  const sel = $derived(editor.find(editor.selected));
  /** Cor mostrada: a da anotação selecionada ou a da ferramenta. */
  const shown = $derived(sel?.color ?? editor.color);
  const drawing = $derived(["ink", "rectangle", "ellipse", "line", "arrow"].includes(editor.tool));

  /** Motivo de a ferramenta estar desativada, ou "" (R8). */
  function denied(id: Tool): string {
    const perm = toolPerm(id);
    return perm && !can(protection, perm) ? t(PERM_REASON[perm]) : "";
  }
  const canModify = $derived(can(protection, "modify"));

  function pick(c: PdfRgb) {
    if (sel) onrecolor(c);
    else editor.setColor(c);
  }
  function choose(id: Tool) {
    editor.tool = id;
    if (id !== "select") editor.selected = null;
  }
</script>

<div class="ebar" role="toolbar" aria-label={t("Ferramentas de edição")}>
  {#each TOOLS as group, g (g)}
    {#if g}<span class="sep"></span>{/if}
    {#each group as tool (tool.id)}
      {@const Icon = tool.icon}
      {@const why = denied(tool.id)}
      <button
        type="button"
        aria-label={t(tool.label)}
        title={why || t(tool.label)}
        disabled={!!why}
        aria-pressed={editor.tool === tool.id}
        data-tool={tool.id}
        class:on={editor.tool === tool.id}
        onclick={() => choose(tool.id)}
      >
        <Icon size={16} />
      </button>
    {/each}
  {/each}
  <button
    type="button"
    aria-label={t("Assinatura")}
    title={denied("stamp") || t("Assinatura")}
    disabled={!!denied("stamp")}
    aria-pressed={editor.tool === "stamp"}
    data-tool="stamp"
    class:on={editor.tool === "stamp"}
    onclick={onsign}
  >
    <Signature size={16} />
  </button>
  <span class="sep"></span>
  <div class="colors" role="group" aria-label={sel ? t("Cor da anotação") : t("Cor")}>
    {#each swatches as { c, name }, i (i)}
      <button
        type="button"
        class="swatch"
        aria-label={t(name)}
        title={t(name)}
        aria-pressed={sameColor(c, shown)}
        style:--c={toHex(c)}
        onclick={() => pick(c)}
      ></button>
    {/each}
  </div>
  {#if drawing}
    <select class="pick" aria-label={t("Espessura")} title={t("Espessura")} bind:value={editor.width}>
      {#each WIDTHS as w (w)}<option value={w}>{w} pt</option>{/each}
    </select>
  {:else if editor.tool === "textBox" || editor.tool === "text"}
    <select class="pick" aria-label={t("Tamanho do texto")} title={t("Tamanho do texto")} bind:value={editor.size}>
      {#each SIZES as s (s)}<option value={s}>{s} pt</option>{/each}
    </select>
  {/if}
  {#if sel}
    <button type="button" aria-label={t("Excluir anotação")} title={t("Excluir anotação")} onclick={onremove} disabled={editor.busy}>
      <Trash2 size={16} />
    </button>
  {/if}
  {#if isMarkup(editor.tool)}
    <span class="hint">{t("Selecione o texto na página.")}</span>
  {:else if editor.tool === "stamp"}
    <span class="hint">{t("Clique ou arraste na página para pôr a assinatura.")}</span>
  {:else if editor.tool === "text"}
    <span class="hint">{t("Clique na página onde o texto começa.")}</span>
  {:else if editor.tool === "retext"}
    <span class="hint">{t("Clique numa linha de texto para trocá-la.")}</span>
  {:else if editor.tool === "erase"}
    <span class="hint">{t("Arraste sobre a área. O conteúdo por baixo continua no arquivo: não é tarja de sigilo.")}</span>
  {/if}
  <span class="grow"></span>
  <button type="button" aria-label={t("Desfazer")} title={t("Desfazer")} disabled={!edit.canUndo || editor.busy} onclick={() => void editor.undo()}>
    <Undo2 size={16} />
  </button>
  <button type="button" aria-label={t("Refazer")} title={t("Refazer")} disabled={!edit.canRedo || editor.busy} onclick={() => void editor.redo()}>
    <Redo2 size={16} />
  </button>
  {#if form}
    <button type="button" class="text" data-action="flatten" title={canModify ? t("Grava uma cópia em que os campos viram parte da página") : t(PERM_REASON.modify)} disabled={editor.busy || !canModify} onclick={onflatten}>
      <span>{t("Salvar como achatado…")}</span>
    </button>
  {/if}
  <!-- Sem `editor.busy`: o clique que tira o foco de um campo dispara a
       gravação dele, e o salvar espera a fila. -->
  <button type="button" class="save" disabled={!edit.modified} onclick={onsave}>
    <Save size={16} />
    <span>{t("Salvar")}</span>
  </button>
</div>

<style>
  .ebar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px;
    padding: 4px 10px;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }
  .sep {
    width: 1px;
    height: 18px;
    background: var(--border);
    margin: 0 4px;
  }
  .grow {
    flex: 1;
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-width: 28px;
    height: 28px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
    font: inherit;
  }
  button:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  button:disabled {
    opacity: 0.4;
    cursor: default;
  }
  button.on {
    background: var(--bg-hover);
    color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  button.text {
    padding: 0 10px;
  }
  button.save {
    padding: 0 10px;
    background: var(--primary);
    color: var(--primary-text);
  }
  button.save:hover:not(:disabled) {
    background: var(--primary);
    filter: brightness(1.08);
  }
  .colors {
    display: inline-flex;
    gap: 3px;
  }
  .swatch {
    min-width: 0;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: var(--c);
    box-shadow: inset 0 0 0 1px rgb(0 0 0 / 0.2);
  }
  .swatch:hover:not(:disabled) {
    background: var(--c);
    transform: scale(1.1);
  }
  .swatch[aria-pressed="true"] {
    box-shadow:
      0 0 0 2px var(--bg),
      0 0 0 4px var(--accent);
  }
  .pick {
    height: 28px;
    padding: 0 6px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .hint {
    color: var(--text-muted);
    margin-left: 6px;
    white-space: nowrap;
  }
  button:focus-visible,
  .pick:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
</style>
