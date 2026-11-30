<script lang="ts">
  import { untrack } from "svelte";
  import { t } from "../i18n.svelte";
  import type { PdfFieldValue, PdfFormField } from "../api";
  import type { PdfEditor } from "./editor.svelte";
  import { choiceValue, cleanText, clicked, controls, fontPx, textValue } from "./form";

  // Campos de formulário de uma página (spec 37 R14) como controles por cima
  // do widget, no palco da página (pontos × zoom). O Tab segue a ordem da
  // lista do PDF; o valor vira uma operação ao sair do campo (ou Enter) e a
  // aparência gravada aparece na imagem da página quando o trabalhador a
  // redesenha. Com uma ferramenta de desenho ativa, os campos ficam inertes.
  let { index, zoom, editor, fields, inert }: {
    index: number;
    zoom: number;
    editor: PdfEditor;
    fields: PdfFormField[];
    inert: boolean;
  } = $props();

  /** Texto digitado e ainda não gravado, por nome do campo. */
  let drafts = $state<Record<string, string>>({});
  /** Campos com gravação já na fila (o desmontar não grava de novo). */
  const saving = new Set<string>();
  const list = $derived(controls(fields));
  const z = (v: number) => v * zoom;
  const ALIGN = ["left", "center", "right"];

  async function commit(field: PdfFormField, value: PdfFieldValue | null) {
    if (!value || field.readOnly) {
      delete drafts[field.name];
      return;
    }
    saving.add(field.name);
    try {
      const ok = await editor.setField(field.name, value);
      if (ok) await editor.loadFields(index).catch(() => {});
    } finally {
      saving.delete(field.name);
      delete drafts[field.name];
    }
  }

  // Página que sai da tela (ou janela que fecha) com texto digitado e
  // ainda não gravado: grava ao desmontar.
  $effect(() => {
    return () => {
      const pending = untrack(() => ({ ...drafts }));
      const list = untrack(() => fields);
      for (const [name, text] of Object.entries(pending)) {
        if (saving.has(name)) continue;
        const field = list.find((f) => f.name === name);
        const value = field && textValue(field, text);
        if (value) void editor.setField(name, value);
      }
    };
  });

  function textOf(field: PdfFormField): string {
    return drafts[field.name] ?? field.text;
  }

  function onkey(e: KeyboardEvent, field: PdfFormField) {
    if (e.key === "Escape") {
      // Desfaz o que foi digitado e devolve o foco ao documento. O valor
      // volta antes de sair do campo, senão o `change` gravaria o digitado.
      delete drafts[field.name];
      (e.currentTarget as HTMLInputElement | HTMLTextAreaElement).value = field.text;
      (e.currentTarget as HTMLElement).blur();
      (e.currentTarget as HTMLElement).closest<HTMLElement>(".scroller")?.focus({ preventScroll: true });
      e.preventDefault();
      e.stopPropagation();
    }
  }

  function listValues(e: Event): string[] {
    return [...(e.currentTarget as HTMLSelectElement).selectedOptions].map((o) => o.value);
  }
</script>

<div class="form" class:inert>
  {#each list as { field, widget } (`${field.name}:${widget.index}`)}
    {@const r = widget.rect}
    {@const style = `left:${z(r[0])}px;top:${z(r[1])}px;width:${z(r[2] - r[0])}px;height:${z(r[3] - r[1])}px;font-size:${fontPx(field, widget, zoom)}px;text-align:${ALIGN[field.align] ?? "left"}`}
    {#if field.kind === "text" && field.multiline}
      <textarea
        class="ctl"
        {style}
        aria-label={field.name}
        aria-required={field.required}
        readonly={field.readOnly}
        tabindex={inert ? -1 : 0}
        maxlength={field.maxLen ?? undefined}
        value={textOf(field)}
        oninput={(e) => (drafts[field.name] = e.currentTarget.value)}
        onchange={(e) => void commit(field, textValue(field, e.currentTarget.value))}
        onkeydown={(e) => onkey(e, field)}
      ></textarea>
    {:else if field.kind === "text" || (field.kind === "combo" && field.editable)}
      <input
        class="ctl"
        {style}
        type={field.password ? "password" : "text"}
        aria-label={field.name}
        aria-required={field.required}
        readonly={field.readOnly}
        tabindex={inert ? -1 : 0}
        maxlength={field.maxLen ?? undefined}
        list={field.kind === "combo" ? `pdf-opts-${index}-${widget.index}` : undefined}
        value={textOf(field)}
        oninput={(e) => (drafts[field.name] = cleanText(field, e.currentTarget.value))}
        onchange={(e) => void commit(field, textValue(field, e.currentTarget.value))}
        onkeydown={(e) => onkey(e, field)}
      />
      {#if field.kind === "combo"}
        <datalist id="pdf-opts-{index}-{widget.index}">
          {#each field.options as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
        </datalist>
      {/if}
    {:else if field.kind === "combo"}
      <select
        class="ctl"
        {style}
        aria-label={field.name}
        aria-required={field.required}
        disabled={field.readOnly}
        tabindex={inert ? -1 : 0}
        value={field.text}
        onchange={(e) => void commit(field, textValue(field, e.currentTarget.value))}
      >
        {#if !field.options.some((o) => o.value === field.text)}<option value={field.text}>{field.text}</option>{/if}
        {#each field.options as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
      </select>
    {:else if field.kind === "list"}
      <select
        class="ctl"
        {style}
        multiple={field.multiSelect}
        size={Math.max(2, field.options.length)}
        aria-label={field.name}
        aria-required={field.required}
        disabled={field.readOnly}
        tabindex={inert ? -1 : 0}
        onchange={(e) => void commit(field, choiceValue(field, listValues(e)))}
      >
        {#each field.options as o (o.value)}
          <option value={o.value} selected={field.values.includes(o.value)}>{o.label}</option>
        {/each}
      </select>
    {:else}
      {@const on = !!widget.on && field.state === widget.on}
      <button
        type="button"
        class="ctl box"
        class:radio={field.kind === "radio"}
        {style}
        role={field.kind === "radio" ? "radio" : "checkbox"}
        aria-checked={on}
        aria-label={field.kind === "radio" ? `${field.name}: ${widget.on ?? ""}` : field.name}
        aria-required={field.required}
        disabled={field.readOnly}
        tabindex={inert ? -1 : 0}
        title={field.readOnly ? t("Campo somente leitura") : undefined}
        onclick={() => {
          const next = clicked(field, widget);
          if (next !== undefined) void commit(field, { type: "state", state: next });
        }}
      >
        {#if on}<span aria-hidden="true">{field.kind === "radio" ? "●" : "✓"}</span>{/if}
      </button>
    {/if}
  {/each}
</div>

<style>
  .form {
    position: absolute;
    inset: 0;
    z-index: 4;
    pointer-events: none;
  }
  .ctl {
    position: absolute;
    box-sizing: border-box;
    margin: 0;
    padding: 0 2px;
    border: 1px solid rgb(37 99 235 / 0.35);
    border-radius: 0;
    background: rgb(232 240 254);
    color: #111;
    font-family: Helvetica, Arial, sans-serif;
    line-height: 1.15;
    pointer-events: auto;
    color-scheme: light;
  }
  .form.inert .ctl {
    pointer-events: none;
  }
  .ctl:focus {
    outline: 2px solid #2563eb;
    outline-offset: 0;
    background: #fff;
  }
  .ctl[readonly],
  .ctl:disabled {
    background: rgb(244 244 245);
    color: #3f3f46;
    border-color: rgb(161 161 170 / 0.5);
  }
  textarea.ctl {
    resize: none;
    padding: 1px 2px;
  }
  select.ctl {
    padding: 0;
  }
  .box {
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    cursor: pointer;
    font-weight: 700;
  }
  .box:disabled {
    cursor: default;
  }
  .box.radio {
    border-radius: 50%;
  }
</style>
