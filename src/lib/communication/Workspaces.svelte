<script lang="ts">
  import { Trash2 } from "@lucide/svelte";
  import { api, type ServiceView, type Snapshot, type Split } from "../api";
  import { t } from "../i18n.svelte";
  import { items, createItem, matchesScope, scopeOf } from "./records";
  import { accountLabel, type Boards, type Change } from "./hub";
  let {
    services,
    split,
    boards,
    busy,
    change,
    onopen,
  }: {
    services: ServiceView[];
    split: Split | null;
    boards: Boards;
    busy: boolean;
    change: Change;
    onopen: (p: Promise<Snapshot>) => void;
  } = $props();
  let title = $state("");
  const current = $derived(split?.panes.map((id) => services.find((s) => s.id === id && !s.detached)));
  const rows = $derived(
    services.flatMap((s) =>
      items(boards[s.id] ?? [], "workspace").map((row) => {
        const panes = row.data.panes.map((saved) =>
          services.find((x) => !x.detached && matchesScope(x, saved)),
        );
        return { s, row, panes, available: panes.length >= 2 && panes.every(Boolean) };
      }),
    ),
  );
  async function save() {
    if (!title.trim() || !current?.length || current.some((s) => !s)) return;
    const panes = current.map((s) => scopeOf(s!));
    if (
      await change(
        current[0]!,
        createItem({ kind: "workspace", panes, title: title.trim(), vertical: split?.dir === "rows" }),
      )
    )
      title = "";
  }
</script>

<div class="stack">
  <h3>{t("Espaços de trabalho")}</h3>
  <small
    >{t(
      "Salve a ordem e a orientação de duas ou três contas na tela dividida. As contas abrem em partes iguais.",
    )}</small
  >
  {#if current && current.every(Boolean)}
    <form
      class="box"
      onsubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <h4>{current.map((s) => accountLabel(s!)).join(" / ")}</h4>
      <div class="line">
        <input
          class="input"
          placeholder={t("Nome do espaço")}
          aria-label={t("Nome do espaço")}
          maxlength="40"
          required
          bind:value={title}
        />
        <button class="btn" disabled={busy || !title.trim()}>{t("Salvar divisão atual")}</button>
      </div>
    </form>
  {:else}
    <p class="muted">
      {t("Use Dividir a tela na barra superior. Depois volte aqui para salvar a combinação.")}
    </p>
  {/if}
  {#each rows as { s, row, panes, available } (s.id + row.key)}
    <article class="box">
      <h4>{row.data.title}</h4>
      {#if available}
        <p class="muted">{panes.map((p) => accountLabel(p!)).join(" / ")}</p>
      {:else}
        <p class="muted">{t("Uma conta mudou, está em outra janela ou está fora deste modo.")}</p>
      {/if}
      <div class="line">
        <button
          class="btn"
          disabled={!available}
          onclick={() => {
            if (available) onopen(api.centralWorkspace(panes as ServiceView[], row.data.vertical));
          }}>{t("Abrir espaço")}</button
        >
        <button
          class="icon-btn"
          aria-label={t("Remover espaço")}
          disabled={busy}
          onclick={() => change(s, row, true)}><Trash2 size={15} /></button
        >
      </div>
    </article>
  {/each}
</div>
