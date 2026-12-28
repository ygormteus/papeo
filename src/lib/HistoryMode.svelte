<script lang="ts">
  import { t } from "./i18n.svelte";
  let { full = $bindable(false) }: { full: boolean } = $props();
</script>

<button type="button" aria-pressed={full} onclick={() => (full = !full)}>
  {full ? t("Economizar memória na lista") : t("Mostrar toda a lista para leitura e seleção")}
</button>

<style>
  button {
    flex: none;
    display: block;
    align-self: center;
    font: inherit;
    font-size: 11px;
    color: var(--text-muted);
    background: transparent;
    border: 0;
    cursor: pointer;
    padding: 5px 8px;
  }
  button:hover,
  button:focus-visible {
    color: var(--primary);
    text-decoration: underline;
  }
</style>
