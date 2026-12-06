<script lang="ts" module>
  import type { RunFmt as Run } from "./types";

  export interface ToolState {
    run: Run;
    /** Formatação efetiva (estilo por baixo da direta): o que a fonte e o
     *  tamanho mostram. */
    shown: Run;
    style: string;
    align: number;
    /** Linha: `""` simples ou o múltiplo (`"1.5"`, `"2"`). */
    line: string;
    bullet: boolean;
    numbered: boolean;
    inTable: boolean;
    locked: boolean;
  }
</script>

<script lang="ts">
  // Barra de formatação do documento (spec 50 R5–R9).
  import {
    AlignCenter,
    AlignJustify,
    AlignLeft,
    AlignRight,
    Baseline,
    Bold,
    Highlighter,
    ImagePlus,
    IndentDecrease,
    IndentIncrease,
    Italic,
    List,
    ListOrdered,
    Redo2,
    RemoveFormatting,
    Save,
    Search,
    SeparatorHorizontal,
    Strikethrough,
    Subscript,
    Superscript,
    Table2,
    Underline,
    Undo2,
  } from "@lucide/svelte";
  import { modKey } from "../api";
  import { t } from "../i18n.svelte";
  import ColorButton from "../sheet/ColorButton.svelte";
  import type { RunFmt } from "./types";


  let {
    state: s,
    styles,
    fonts,
    canUndo,
    canRedo,
    busy,
    readOnly,
    onundo,
    onredo,
    onsave,
    onrun,
    onclear,
    onstyle,
    onalign,
    onindent,
    online,
    onlist,
    onpagebreak,
    ontable,
    onimage,
    onfind,
    ontableop,
  }: {
    state: ToolState;
    styles: { id: string; name: string }[];
    fonts: string[];
    canUndo: boolean;
    canRedo: boolean;
    busy: boolean;
    readOnly: boolean;
    onundo: () => void;
    onredo: () => void;
    onsave: () => void;
    onrun: (change: Partial<Record<keyof RunFmt, unknown>>) => void;
    onclear: () => void;
    onstyle: (id: string) => void;
    onalign: (a: number) => void;
    onindent: (delta: 1 | -1) => void;
    online: (v: string) => void;
    onlist: (bullet: boolean) => void;
    onpagebreak: () => void;
    ontable: () => void;
    onimage: () => void;
    onfind: () => void;
    ontableop: (op: string) => void;
  } = $props();

  const SIZES = [8, 9, 10, 10.5, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72];
  const size = $derived(s.shown.size ? s.shown.size / 2 : 11);
  const font = $derived(s.shown.font ?? "");
  const fontList = $derived(font && !fonts.includes(font) ? [font, ...fonts] : fonts);
  const off = $derived(readOnly || s.locked);
  const hex = (c: string | null) => (c ? c.replace("#", "").toUpperCase() : null);
  // Impede que o clique tire o foco (e a seleção) do texto.
  const keep = (e: MouseEvent) => e.preventDefault();
</script>

<div class="toolbar" role="toolbar" aria-label={t("Ferramentas do documento")} onmousedown={keep} tabindex="-1">
  <div class="group">
    <button class="tool" onclick={onsave} disabled={busy || readOnly} aria-label={t("Salvar")} title={t("Salvar ({atalho}S)", { atalho: modKey })}><Save size={16} /></button>
    <button class="tool" onclick={onundo} disabled={!canUndo} aria-label={t("Desfazer")} title={t("Desfazer ({atalho}Z)", { atalho: modKey })}><Undo2 size={16} /></button>
    <button class="tool" onclick={onredo} disabled={!canRedo} aria-label={t("Refazer")} title={t("Refazer ({atalho}Y)", { atalho: modKey })}><Redo2 size={16} /></button>
  </div>
  <span class="sep"></span>
  <select class="style" value={s.style} onchange={(e) => onstyle(e.currentTarget.value)} disabled={off} aria-label={t("Estilo")} title={t("Estilo")}>
    {#if !styles.some((st) => st.id === s.style)}<option value={s.style} disabled>{s.style || "—"}</option>{/if}
    {#each styles as st (st.id)}<option value={st.id}>{st.name}</option>{/each}
  </select>
  <select class="font" value={font} onchange={(e) => onrun({ font: e.currentTarget.value })} disabled={off} aria-label={t("Fonte")} title={t("Fonte")}>
    {#if !font}<option value="" disabled>—</option>{/if}
    {#each fontList as f (f)}<option value={f}>{f}</option>{/each}
  </select>
  <select class="size" value={String(size)} onchange={(e) => onrun({ size: Math.round(+e.currentTarget.value * 2) })} disabled={off} aria-label={t("Tamanho")} title={t("Tamanho")}>
    {#if !SIZES.includes(size)}<option value={String(size)}>{size}</option>{/if}
    {#each SIZES as n (n)}<option value={String(n)}>{n}</option>{/each}
  </select>
  <span class="sep"></span>
  <div class="group">
    <button class="tool" class:on={s.run.bold} onclick={() => onrun({ bold: !s.run.bold })} disabled={off} aria-label={t("Negrito")} title={t("Negrito ({atalho}B)", { atalho: modKey })}><Bold size={16} /></button>
    <button class="tool" class:on={s.run.italic} onclick={() => onrun({ italic: !s.run.italic })} disabled={off} aria-label={t("Itálico")} title={t("Itálico ({atalho}I)", { atalho: modKey })}><Italic size={16} /></button>
    <button class="tool" class:on={!!s.run.underline} onclick={() => onrun({ underline: s.run.underline ? null : "single" })} disabled={off} aria-label={t("Sublinhado")} title={t("Sublinhado ({atalho}U)", { atalho: modKey })}><Underline size={16} /></button>
    <button class="tool" class:on={s.run.strike} onclick={() => onrun({ strike: !s.run.strike })} disabled={off} aria-label={t("Tachado")} title={t("Tachado")}><Strikethrough size={16} /></button>
    <button class="tool" class:on={s.run.vert === 1} onclick={() => onrun({ vert: s.run.vert === 1 ? null : 1 })} disabled={off} aria-label={t("Sobrescrito")} title={t("Sobrescrito")}><Superscript size={16} /></button>
    <button class="tool" class:on={s.run.vert === 2} onclick={() => onrun({ vert: s.run.vert === 2 ? null : 2 })} disabled={off} aria-label={t("Subscrito")} title={t("Subscrito")}><Subscript size={16} /></button>
    {#if !off}
      <ColorButton icon={Baseline} label={t("Cor do texto")} noneLabel={t("Automática")} value={s.run.color ? `#${s.run.color}` : undefined} fallback="#000000" onpick={(c) => onrun({ color: hex(c) })} />
      <ColorButton icon={Highlighter} label={t("Realce")} noneLabel={t("Sem realce")} value={s.run.highlight ? `#${s.run.highlight}` : undefined} fallback="#FFFF00" onpick={(c) => onrun({ highlight: hex(c) })} />
    {/if}
    <button class="tool" onclick={onclear} disabled={off} aria-label={t("Limpar formatação")} title={t("Limpar formatação")}><RemoveFormatting size={16} /></button>
  </div>
  <span class="sep"></span>
  <div class="group">
    {#each [[0, AlignLeft, t("Alinhar à esquerda")], [1, AlignCenter, t("Centralizar")], [2, AlignRight, t("Alinhar à direita")], [3, AlignJustify, t("Justificar")]] as const as [a, Icon, label] (a)}
      <button class="tool" class:on={s.align === a} onclick={() => onalign(a)} disabled={off} aria-label={label} title={label}><Icon size={16} /></button>
    {/each}
    <button class="tool" onclick={() => onindent(-1)} disabled={off} aria-label={t("Diminuir recuo")} title={t("Diminuir recuo")}><IndentDecrease size={16} /></button>
    <button class="tool" onclick={() => onindent(1)} disabled={off} aria-label={t("Aumentar recuo")} title={t("Aumentar recuo")}><IndentIncrease size={16} /></button>
    <select class="line" value={s.line} onchange={(e) => online(e.currentTarget.value)} disabled={off} aria-label={t("Espaçamento entre linhas")} title={t("Espaçamento entre linhas")}>
      {#if !["1", "1.15", "1.5", "2", "3"].includes(s.line)}<option value={s.line}>{s.line || "—"}</option>{/if}
      <option value="1">1,0</option>
      <option value="1.15">1,15</option>
      <option value="1.5">1,5</option>
      <option value="2">2,0</option>
      <option value="3">3,0</option>
    </select>
    <button class="tool" class:on={s.bullet} onclick={() => onlist(true)} disabled={off} aria-label={t("Lista com marcadores")} title={t("Lista com marcadores")}><List size={16} /></button>
    <button class="tool" class:on={s.numbered} onclick={() => onlist(false)} disabled={off} aria-label={t("Lista numerada")} title={t("Lista numerada")}><ListOrdered size={16} /></button>
  </div>
  <span class="sep"></span>
  <div class="group">
    <button class="tool" onclick={onpagebreak} disabled={off} aria-label={t("Quebra de página")} title={t("Quebra de página ({atalho}Enter)", { atalho: modKey })}><SeparatorHorizontal size={16} /></button>
    <button class="tool" onclick={ontable} disabled={off} aria-label={t("Inserir tabela")} title={t("Inserir tabela")}><Table2 size={16} /></button>
    <button class="tool" onclick={onimage} disabled={off} aria-label={t("Inserir imagem")} title={t("Inserir imagem")}><ImagePlus size={16} /></button>
    <button class="tool" onclick={onfind} aria-label={t("Localizar e substituir")} title={t("Localizar ({atalho}F)", { atalho: modKey })}><Search size={16} /></button>
  </div>
  {#if s.inTable && !readOnly}
    <span class="sep"></span>
    <select class="tableop" value="" onchange={(e) => { ontableop(e.currentTarget.value); e.currentTarget.value = ""; }} aria-label={t("Tabela")} title={t("Tabela")}>
      <option value="" disabled>{t("Tabela…")}</option>
      <option value="rowAbove">{t("Inserir linha acima")}</option>
      <option value="rowBelow">{t("Inserir linha abaixo")}</option>
      <option value="colLeft">{t("Inserir coluna à esquerda")}</option>
      <option value="colRight">{t("Inserir coluna à direita")}</option>
      <option value="deleteRow">{t("Excluir linha")}</option>
      <option value="deleteCol">{t("Excluir coluna")}</option>
      <option value="deleteTable">{t("Excluir tabela")}</option>
    </select>
  {/if}
</div>

<style>
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
    flex: none;
  }

  .group {
    display: inline-flex;
    align-items: center;
    gap: 1px;
  }

  .sep {
    width: 1px;
    height: 20px;
    margin: 0 2px;
    background: var(--border);
  }

  .tool {
    display: inline-grid;
    place-items: center;
    width: 30px;
    height: 30px;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: inherit;
  }

  .tool:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .tool:disabled {
    opacity: 0.4;
    cursor: default;
  }

  .tool.on {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
  }

  select {
    height: 28px;
  }

  .style {
    width: 140px;
  }

  .font {
    width: 150px;
  }

  .size {
    width: 64px;
  }

  .line {
    width: 64px;
    margin-left: 2px;
  }
</style>
