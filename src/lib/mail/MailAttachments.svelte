<script lang="ts" module>
  export interface ComposeFile {
    name: string;
    mime: string;
    size: number;
    data: string;
  }
</script>

<script lang="ts">
  import { tick } from "svelte";
  import { ChevronDown, ChevronUp, CircleAlert, Paperclip, Trash2, X } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import { fitting } from "./attachments";
  import { size } from "./format";

  // Anexos do editor (spec 63): uma linha só enquanto recolhida, para não
  // tirar espaço do texto; aberta, rola dentro da própria altura.

  let {
    files = $bindable(),
    unavailable = $bindable(),
    limit,
    locked,
    onclear,
    onempty,
  }: {
    files: ComposeFile[];
    /** Anexos da original que não vieram, com a razão (spec 42, R28). */
    unavailable: { name: string; reason: string }[];
    /** Soma máxima, em bytes. */
    limit: number;
    /** "Remover todos" desligado (lendo anexo ou enviando). */
    locked: boolean;
    /** Pediu para remover todos: quem usa confirma. */
    onclear: () => void;
    /** Tirou o último: o foco precisa de outro lugar. */
    onempty: () => void;
  } = $props();

  const GAP = 6;
  /** Lugar reservado para o "+N". */
  const MORE = 44;

  let expanded = $state(false);
  let list: HTMLUListElement | undefined = $state();
  let toggle: HTMLButtonElement | undefined = $state();
  let rootWidth = $state(0);
  let stripWidth = $state(0);
  let widths = $state<number[]>([]);

  const count = $derived(files.length + unavailable.length);
  const total = $derived(files.reduce((n, f) => n + f.size, 0));
  // Um indisponível traz a razão na linha de baixo: com outros, já não é
  // uma linha só.
  const compact = $derived(
    unavailable.length ? count > 1 : fitting(widths, rootWidth, GAP, 0) < widths.length,
  );
  const collapsed = $derived(compact && !expanded);
  const shown = $derived(collapsed ? fitting(widths, stripWidth, GAP, MORE) : files.length);
  const shownWidth = $derived(
    shown ? widths.slice(0, shown).reduce((n, w) => n + w, 0) + GAP * (shown - 1) : 0,
  );

  // A largura de cada anexo é a mesma recolhida ou aberta.
  $effect(() => {
    void files;
    void rootWidth;
    widths = Array.from(list?.querySelectorAll<HTMLElement>("li.file") ?? [], (li) =>
      Math.ceil(li.getBoundingClientRect().width),
    );
  });
  $effect(() => {
    if (!compact) expanded = false;
  });

  /** O aviso deixa de ser botão com a lista aberta: o foco vai ao "Mostrar
   * menos". */
  function openMissing() {
    expanded = true;
    toggle?.focus();
  }

  /** Tira um anexo e mantém o foco por perto (R6). */
  async function remove(kind: "file" | "missing", index: number) {
    if (kind === "file") files = files.filter((_, i) => i !== index);
    else unavailable = unavailable.filter((_, i) => i !== index);
    await tick();
    // Outra volta: a medida nova muda quantos aparecem.
    await tick();
    if (!count) return onempty();
    const at = kind === "file" ? index : files.length + index;
    const buttons = Array.from(list?.querySelectorAll<HTMLElement>("li:not(.out) button") ?? []);
    (buttons[Math.min(at, buttons.length - 1)] ?? toggle)?.focus();
  }
</script>

<div class="attachments" role="group" aria-label={t("Anexos")}>
  <div class="inner" class:collapsed bind:clientWidth={rootWidth}>
    {#if compact}
      <div class="head">
        <span class="summary">
          <Paperclip size={13} />
          {count === 1 ? t("1 anexo") : t("{n} anexos", { n: count })} · {t("{total} de {limite}", { total: size(total), limite: `${limit / 1024 / 1024} MB` })}
        </span>
        {#if unavailable.length}
          {#snippet missing()}
            <CircleAlert size={13} />
            {unavailable.length === 1 ? t("1 indisponível") : t("{n} indisponíveis", { n: unavailable.length })}
          {/snippet}
          {#if expanded}
            <span class="text-btn warn">{@render missing()}</span>
          {:else}
            <button type="button" class="text-btn warn" onclick={openMissing}>{@render missing()}</button>
          {/if}
        {/if}
      </div>
    {/if}
    <div class="strip" bind:clientWidth={stripWidth}>
      <ul
        bind:this={list}
        id="compose-attachments"
        class:scroll={compact && expanded}
        style:width={collapsed ? `${shownWidth}px` : undefined}
      >
        {#each files as file, i (i)}
          <li class="file" class:out={i >= shown}>
            <Paperclip size={13} />
            <span class="name" title={file.name}>{file.name}</span>
            <span class="size">{size(file.size)}</span>
            <button type="button" class="icon-btn ghost" aria-label={t("Tirar {nome}", { nome: file.name })} onclick={() => remove("file", i)}>
              <X size={14} />
            </button>
          </li>
        {/each}
        {#if !collapsed}
          {#each unavailable as file, i (i)}
            <li class="missing" title={file.reason}>
              <CircleAlert size={13} />
              <span class="name">{file.name}</span>
              <span class="reason">{t("Indisponível: {razao}", { razao: file.reason })}</span>
              <button type="button" class="icon-btn ghost" aria-label={t("Tirar {nome}", { nome: file.name })} onclick={() => remove("missing", i)}>
                <X size={14} />
              </button>
            </li>
          {/each}
        {/if}
      </ul>
      {#if collapsed && shown && shown < files.length}<span class="more">+{files.length - shown}</span>{/if}
    </div>
    {#if compact}
      <div class="actions">
        {#if expanded}
          <button type="button" class="text-btn danger" onclick={onclear} disabled={locked}>
            <Trash2 size={13} /> {t("Remover todos")}
          </button>
        {/if}
        <button
          type="button"
          class="text-btn"
          bind:this={toggle}
          aria-expanded={expanded}
          aria-controls="compose-attachments"
          onclick={() => (expanded = !expanded)}
        >
          {#if expanded}{t("Mostrar menos")} <ChevronUp size={13} />{:else}{t("Mostrar todos")} <ChevronDown size={13} />{/if}
        </button>
      </div>
    {/if}
  </div>
</div>

<style>
  .attachments {
    container-type: inline-size;
    flex-shrink: 0;
    padding: 6px 16px;
    border-top: 1px solid var(--border);
    font-size: 12.5px;
  }
  .inner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
  }
  .inner.collapsed {
    flex-wrap: nowrap;
  }
  .head,
  .actions {
    display: flex;
    align-items: center;
    gap: 4px 10px;
    min-width: 0;
  }
  .actions {
    flex: none;
    margin-left: auto;
  }
  .summary {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--text-muted);
    white-space: nowrap;
  }
  /* Aberta: a lista vai para baixo do resumo e dos botões. */
  .strip {
    order: 1;
    flex: 1 0 100%;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .collapsed .strip {
    order: 0;
    flex: 1 1 0;
    overflow: hidden;
  }
  ul {
    flex: 1;
    min-width: 0;
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  ul.scroll {
    max-height: 140px;
    overflow-y: auto;
  }
  .collapsed ul {
    flex: none;
    flex-wrap: nowrap;
    overflow: hidden;
  }
  li {
    display: flex;
    align-items: center;
    gap: 6px;
    box-sizing: border-box;
    padding: 1px 2px 1px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }
  .file {
    flex: none;
    max-width: 260px;
  }
  .out {
    visibility: hidden;
  }
  li :global(svg),
  .summary :global(svg),
  .text-btn :global(svg) {
    flex: none;
  }
  li .icon-btn {
    flex: none;
    width: 26px;
    height: 26px;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .size {
    flex: none;
    color: var(--text-faint);
  }
  .more {
    flex: none;
    color: var(--text-muted);
  }
  /* Anexo da original que não veio (spec 42, R28): à vista, sem ir. */
  .missing {
    flex-wrap: wrap;
    max-width: 100%;
    border-style: dashed;
    color: var(--warn-text);
  }
  .missing .name {
    flex: 1;
    min-width: 0;
  }
  .reason {
    order: 1;
    flex-basis: 100%;
    padding: 0 4px 4px 19px;
    color: var(--text-muted);
  }
  .text-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: 26px;
    padding: 0 6px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text);
    font: inherit;
    white-space: nowrap;
    cursor: pointer;
  }
  button.text-btn:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .text-btn.warn {
    color: var(--warn-text);
  }
  span.text-btn {
    cursor: default;
  }
  .text-btn.danger {
    color: var(--danger);
  }
  /* Painel estreito com aviso de indisponível: o aviso desce uma linha em
     vez de sair cortado. */
  @container (max-width: 460px) {
    .head {
      flex-wrap: wrap;
    }
  }
</style>
