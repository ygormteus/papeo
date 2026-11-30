<script lang="ts">
  import {
    AlignCenter,
    AlignLeft,
    AlignRight,
    Baseline,
    Bold,
    Italic,
    PaintBucket,
    Redo2,
    Save,
    SaveAll,
    Strikethrough,
    Underline,
    Undo2,
    WrapText,
  } from "@lucide/svelte";
  import { modKey, type SheetFormatChange, type SheetStyle } from "../api";
  import { t } from "../i18n.svelte";
  import ColorButton from "./ColorButton.svelte";
  import { NUM_KINDS, kindOf, numFormats } from "./format";

  let {
    style,
    lang,
    canUndo,
    canRedo,
    busy,
    onundo,
    onredo,
    onsave,
    onsaveas,
    onformat,
  }: {
    style: SheetStyle;
    lang: "pt" | "en";
    canUndo: boolean;
    canRedo: boolean;
    busy: boolean;
    onundo: () => void;
    onredo: () => void;
    onsave: () => void;
    onsaveas: () => void;
    onformat: (change: SheetFormatChange) => void;
  } = $props();

  const kind = $derived(kindOf(style.numFmt));
  const formats = $derived(numFormats(lang));
  const align = (h: "left" | "center" | "right") => onformat({ h: style.h === h ? "general" : h });
</script>

<div class="toolbar" role="toolbar" aria-label={t("Ferramentas da planilha")}>
  <div class="group">
    <button class="tool" onclick={onsave} disabled={busy} aria-label={t("Salvar")} title={t("Salvar ({atalho}S)", { atalho: modKey })}>
      <Save size={16} />
    </button>
    <button
      class="tool"
      onclick={onsaveas}
      disabled={busy}
      aria-label={t("Salvar como…")}
      title={t("Salvar como… ({atalho}⇧S)", { atalho: modKey })}
    >
      <SaveAll size={16} />
    </button>
  </div>
  <span class="sep" aria-hidden="true"></span>
  <div class="group">
    <button class="tool" onclick={onundo} disabled={!canUndo} aria-label={t("Desfazer")} title={t("Desfazer ({atalho}Z)", { atalho: modKey })}>
      <Undo2 size={16} />
    </button>
    <button class="tool" onclick={onredo} disabled={!canRedo} aria-label={t("Refazer")} title={t("Refazer ({atalho}Y)", { atalho: modKey })}>
      <Redo2 size={16} />
    </button>
  </div>
  <span class="sep" aria-hidden="true"></span>
  <select
    class="select numfmt"
    aria-label={t("Formato de número")}
    title={t("Formato de número")}
    value={kind}
    onchange={(e) => {
      const k = e.currentTarget.value as keyof typeof formats;
      if (k in formats) onformat({ numFmt: formats[k] });
    }}
  >
    {#each NUM_KINDS as option (option.kind)}
      <option value={option.kind}>{t(option.label)}</option>
    {/each}
    {#if kind === "custom"}
      <option value="custom" disabled>{t("Personalizado")}</option>
    {/if}
  </select>
  <span class="sep" aria-hidden="true"></span>
  <div class="group">
    <button
      class="tool"
      class:on={style.b}
      aria-pressed={!!style.b}
      onclick={() => onformat({ b: !style.b })}
      aria-label={t("Negrito")}
      title={t("Negrito ({atalho}B)", { atalho: modKey })}
    >
      <Bold size={16} />
    </button>
    <button
      class="tool"
      class:on={style.i}
      aria-pressed={!!style.i}
      onclick={() => onformat({ i: !style.i })}
      aria-label={t("Itálico")}
      title={t("Itálico ({atalho}I)", { atalho: modKey })}
    >
      <Italic size={16} />
    </button>
    <button
      class="tool"
      class:on={style.u}
      aria-pressed={!!style.u}
      onclick={() => onformat({ u: !style.u })}
      aria-label={t("Sublinhado")}
      title={t("Sublinhado ({atalho}U)", { atalho: modKey })}
    >
      <Underline size={16} />
    </button>
    <button
      class="tool"
      class:on={style.s}
      aria-pressed={!!style.s}
      onclick={() => onformat({ s: !style.s })}
      aria-label={t("Tachado")}
      title={t("Tachado")}
    >
      <Strikethrough size={16} />
    </button>
  </div>
  <span class="sep" aria-hidden="true"></span>
  <div class="group">
    <ColorButton
      icon={Baseline}
      label={t("Cor do texto")}
      noneLabel={t("Automática")}
      value={style.color}
      fallback="#dc2626"
      onpick={(color) => onformat({ color })}
    />
    <ColorButton
      icon={PaintBucket}
      label={t("Cor de fundo")}
      noneLabel={t("Sem preenchimento")}
      value={style.fill}
      fallback="#fde047"
      onpick={(fill) => onformat({ fill })}
    />
  </div>
  <span class="sep" aria-hidden="true"></span>
  <div class="group">
    <button
      class="tool"
      class:on={style.h === "left"}
      aria-pressed={style.h === "left"}
      onclick={() => align("left")}
      aria-label={t("Alinhar à esquerda")}
      title={t("Alinhar à esquerda")}
    >
      <AlignLeft size={16} />
    </button>
    <button
      class="tool"
      class:on={style.h === "center"}
      aria-pressed={style.h === "center"}
      onclick={() => align("center")}
      aria-label={t("Centralizar")}
      title={t("Centralizar")}
    >
      <AlignCenter size={16} />
    </button>
    <button
      class="tool"
      class:on={style.h === "right"}
      aria-pressed={style.h === "right"}
      onclick={() => align("right")}
      aria-label={t("Alinhar à direita")}
      title={t("Alinhar à direita")}
    >
      <AlignRight size={16} />
    </button>
    <button
      class="tool"
      class:on={style.wrap}
      aria-pressed={!!style.wrap}
      onclick={() => onformat({ wrap: !style.wrap })}
      aria-label={t("Quebrar texto")}
      title={t("Quebrar texto")}
    >
      <WrapText size={16} />
    </button>
  </div>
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

  .numfmt {
    width: 130px;
  }
</style>
