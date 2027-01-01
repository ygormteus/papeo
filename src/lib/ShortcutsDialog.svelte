<script lang="ts">
  // Lista de atalhos do teclado (spec 75).
  import Modal from "./Modal.svelte";
  import { isMac } from "./api";
  import { t, tk } from "./i18n.svelte";
  import { SHORTCUTS, keyLabel, type Shortcut } from "./shortcuts";

  let { lock = false, modes = false, onclose }: { lock?: boolean; modes?: boolean; onclose: () => void } = $props();

  const has = (s: Shortcut) => !s.needs || { lock, modes, mac: isMac }[s.needs];
  const SPACE = tk("Espaço");
  const name = (key: string) => (key === "Espaço" ? t(SPACE) : keyLabel(key, isMac));
</script>

<Modal label={t("Atalhos do teclado")} width={560} {onclose}>
  <h2>{t("Atalhos do teclado")}</h2>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div class="groups" role="group" aria-label={t("Atalhos do teclado")} tabindex="0">
    {#each SHORTCUTS as group (group.title)}
      <h3>{t(group.title)}</h3>
      <dl>
        {#each group.items.filter(has) as s (s.label)}
          <div>
            <dt>{t(s.label)}</dt>
            <dd>
              {#each s.keys as combo, i (i)}
                {#if i}<span class="or">{t("ou")}</span>{/if}
                <span class="combo">{#each combo as key (key)}<kbd>{name(key)}</kbd>{/each}</span>
              {/each}
            </dd>
          </div>
        {/each}
      </dl>
    {/each}
  </div>
  <div class="actions"><button class="btn" onclick={onclose}>{t("Fechar")}</button></div>
</Modal>

<style>
  h2 {
    margin: 0 0 8px;
    font-size: 18px;
    font-weight: 600;
  }
  h3 {
    margin: 16px 0 4px;
    font-size: 13px;
    font-weight: 600;
    color: var(--text-muted);
  }
  .groups {
    max-height: min(60vh, 560px);
    overflow-y: auto;
    padding-right: 8px;
  }
  dl {
    margin: 0;
  }
  dl > div {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 4px 16px;
    padding: 6px 0;
    border-bottom: 1px solid var(--border);
    font-size: 13.5px;
  }
  dd {
    margin: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .combo {
    display: inline-flex;
    gap: 3px;
  }
  .or {
    font-size: 12px;
    color: var(--text-muted);
  }
  kbd {
    min-width: 22px;
    padding: 2px 6px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-subtle);
    font: inherit;
    font-size: 12px;
    text-align: center;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    margin-top: 16px;
  }
</style>
