<script lang="ts">
  import { Send } from "@lucide/svelte";
  import { t } from "../i18n.svelte";

  let {
    waiting,
    now,
    undoing,
    onundo,
  }: {
    /** Envios em espera desta conta (spec 16). */
    waiting: { holdId: string; subject: string; until: number }[];
    now: number;
    /** `holdId` do desfazer em curso (`""`: nenhum). */
    undoing: string;
    onundo: (holdId: string) => void;
  } = $props();
</script>

<ul class="sending" aria-label={t("Envios em espera")}>
  {#each waiting as p (p.holdId)}
    <li role="status">
      <Send size={14} />
      <span class="what">{t("Enviando")} <strong>{p.subject || t("(sem assunto)")}</strong></span>
      <span class="secs">{t("em {n} s", { n: Math.max(0, Math.ceil((p.until - now) / 1000)) })}</span>
      <button class="btn" onclick={() => onundo(p.holdId)} disabled={undoing === p.holdId}>{t("Desfazer")}</button>
    </li>
  {/each}
</ul>

<style>
  .sending {
    position: absolute;
    left: 50%;
    bottom: 16px;
    transform: translateX(-50%);
    z-index: 5;
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
    max-width: calc(100% - 32px);
  }
  .sending li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 8px 8px 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    box-shadow: 0 6px 24px rgb(0 0 0 / 0.16);
    font-size: 13px;
  }
  .sending .what {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sending .secs {
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
</style>
