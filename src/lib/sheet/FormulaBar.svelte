<script lang="ts">
  import { t } from "../i18n.svelte";

  let {
    reference,
    text,
    readonly = "",
    editing,
    error,
    onfocusbar,
    oninput,
    oncommit,
    oncancel,
    ongo,
  }: {
    /** `A1`, `B2:C5`… da seleção. */
    reference: string;
    /** Texto do editor (ou o da célula ativa, quando não há edição). */
    text: string;
    /** Célula derramada: a fórmula é a da origem (esta referência), só
     *  para ler (spec 45, R13). */
    readonly?: string;
    editing: boolean;
    error: string;
    /** O foco entrou na barra: começa a editar a célula ativa. */
    onfocusbar: () => void;
    oninput: (text: string) => void;
    oncommit: (move: "down" | "up" | "right" | "left") => void;
    oncancel: () => void;
    /** Referência digitada na caixa de nome: vai até lá. */
    ongo: (ref: string) => void;
  } = $props();

  let refText = $state("");
  let refBox: HTMLInputElement;
  let refFocus = $state(false);
  $effect(() => {
    if (!refFocus) refText = reference;
  });

  function refKey(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      ongo(refText);
      refBox.blur();
    } else if (e.key === "Escape") {
      refText = reference;
      refBox.blur();
    }
  }

  function key(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (e.key === "Enter") {
      e.preventDefault();
      if (e.altKey) {
        const el = e.currentTarget as HTMLTextAreaElement;
        const a = el.selectionStart;
        oninput(`${el.value.slice(0, a)}\n${el.value.slice(el.selectionEnd)}`);
        queueMicrotask(() => el.setSelectionRange(a + 1, a + 1));
      } else oncommit(e.shiftKey ? "up" : "down");
    } else if (e.key === "Escape") {
      e.preventDefault();
      oncancel();
    } else if (e.key === "Tab") {
      e.preventDefault();
      oncommit(e.shiftKey ? "left" : "right");
    }
  }
</script>

<div class="bar">
  <input
    class="ref"
    bind:this={refBox}
    bind:value={refText}
    onfocus={(e) => {
      refFocus = true;
      e.currentTarget.select();
    }}
    onblur={() => (refFocus = false)}
    onkeydown={refKey}
    aria-label={t("Referência da seleção")}
    title={t("Referência da seleção")}
    spellcheck="false"
    autocomplete="off"
  />
  <span class="fx" aria-hidden="true">ƒx</span>
  <textarea
    class="formula"
    class:error={!!error}
    class:readonly={!!readonly}
    rows="1"
    wrap="off"
    value={text}
    readonly={!!readonly}
    title={readonly ? t("Fórmula da matriz dinâmica em {celula} (somente leitura)", { celula: readonly }) : undefined}
    oninput={(e) => oninput(e.currentTarget.value)}
    onfocus={() => {
      if (!editing) onfocusbar();
    }}
    onkeydown={key}
    aria-label={readonly ? t("Fórmula da matriz dinâmica em {celula} (somente leitura)", { celula: readonly }) : t("Barra de fórmulas")}
    aria-invalid={!!error}
    spellcheck="false"
    autocomplete="off"
  ></textarea>
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 10px;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
  }

  .ref {
    width: 96px;
    height: 28px;
    padding: 0 8px;
    border: 1px solid var(--border-strong);
    border-radius: 7px;
    background: var(--bg);
    text-align: center;
    outline: none;
    user-select: text;
    -webkit-user-select: text;
  }

  .fx {
    color: var(--text-faint);
    font-style: italic;
    font-size: 13px;
  }

  .formula {
    flex: 1;
    min-width: 0;
    height: 28px;
    padding: 4px 8px;
    border: 1px solid var(--border-strong);
    border-radius: 7px;
    background: var(--bg);
    resize: none;
    overflow: hidden;
    white-space: pre;
    line-height: 18px;
    font-family: var(--font);
    font-size: 14px;
    outline: none;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }

  .ref:focus,
  .formula:focus {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 22%, transparent);
  }

  .formula.error {
    border-color: var(--danger);
  }

  .formula.readonly {
    color: var(--text-faint);
    background: var(--bg-subtle);
    cursor: default;
  }
</style>
