<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { FileText, LoaderCircle, Send, X } from "@lucide/svelte";
  import { t } from "./i18n.svelte";
  import { size } from "./mail/format";
  import { unnamed } from "./pendingFiles";

  // Arquivos colados ou arrastados, à espera de a pessoa confirmar o envio
  // (spec 29, R18–R20; spec 52, R47).
  let {
    files,
    busy = false,
    note = "",
    onremove,
    oncancel,
    onsend,
  }: {
    files: File[];
    busy?: boolean;
    /** Linha de ajuda (o que acontece com o texto escrito). */
    note?: string;
    onremove: (index: number) => void;
    oncancel: () => void;
    onsend: () => void;
  } = $props();

  // Miniatura das imagens: um endereço por arquivo, solto ao sair da lista.
  let thumbs = $state(new Map<File, string>());
  $effect(() => {
    const list = files;
    untrack(() => {
      const next = new Map<File, string>();
      for (const f of list) {
        if (/^image\/(png|jpeg|webp|gif)$/.test(f.type)) next.set(f, thumbs.get(f) ?? URL.createObjectURL(f));
      }
      for (const [f, url] of thumbs) if (!next.has(f)) URL.revokeObjectURL(url);
      thumbs = next;
    });
  });
  onDestroy(() => {
    for (const url of thumbs.values()) URL.revokeObjectURL(url);
  });

  /** Recorte de tela ou imagem copiada chega sem nome próprio. */
  const label = (f: File) => (unnamed(f) ? t("Imagem colada") : f.name);
</script>

<div class="pending" role="group" aria-label={t("Arquivos para enviar")}>
  <ul>
    {#each files as f, i (f)}
      <li>
        {#if thumbs.get(f)}
          <img src={thumbs.get(f)} alt="" />
        {:else}
          <span class="icon" aria-hidden="true"><FileText size={20} /></span>
        {/if}
        <span class="meta">
          <span class="name" title={label(f)}>{label(f)}</span>
          <span class="size">{size(f.size)}</span>
        </span>
        <button
          class="icon-btn ghost"
          onclick={() => onremove(i)}
          disabled={busy}
          aria-label={t("Tirar {nome}", { nome: label(f) })}
          title={t("Tirar")}
        ><X size={13} /></button>
      </li>
    {/each}
  </ul>
  <div class="row">
    <span class="note">{note}</span>
    <button class="btn" onclick={oncancel} disabled={busy}>{t("Cancelar")}</button>
    <button class="btn btn-primary" onclick={onsend} disabled={busy}>
      {#if busy}<LoaderCircle size={14} class="spin" />{:else}<Send size={14} />{/if}
      {files.length === 1 ? t("Enviar") : t("Enviar {n}", { n: files.length })}
    </button>
  </div>
</div>

<style>
  .pending {
    margin-bottom: 8px;
    padding: 8px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-subtle);
  }
  ul {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    max-height: 168px;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 8px;
    max-width: 240px;
    padding: 4px 4px 4px 6px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
  }
  img,
  .icon {
    flex: none;
    width: 44px;
    height: 44px;
    border-radius: 6px;
  }
  img {
    object-fit: cover;
  }
  .icon {
    display: grid;
    place-items: center;
    background: var(--bg-hover);
    color: var(--text-muted);
  }
  .meta {
    display: grid;
    min-width: 0;
    font-size: 12.5px;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .size {
    color: var(--text-muted);
    font-size: 11.5px;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 8px;
  }
  .note {
    flex: 1;
    min-width: 0;
    color: var(--text-muted);
    font-size: 12px;
  }
  .row .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
</style>
