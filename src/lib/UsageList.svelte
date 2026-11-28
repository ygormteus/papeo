<script lang="ts">
  import { Hourglass } from "@lucide/svelte";
  import { t } from "./i18n.svelte";
  import { api, type Snapshot, type UsageView } from "./api";
  import ServiceAvatar from "./ServiceAvatar.svelte";

  // Tempo de uso por conta (spec 33): cartão no Início (`home`) ou lista nas
  // Configurações, com "Apagar histórico". Busca só ao aparecer e quando o
  // bloqueio, o modo, as contas ou a opção mudam; nada de consulta periódica.
  let {
    snap,
    home = false,
    onerror,
  }: {
    snap: Snapshot;
    home?: boolean;
    onerror?: (err: unknown) => void;
  } = $props();

  let view = $state<UsageView | null>(null);
  let period = $state<"today" | "week">("today");
  let clearing = $state(false);

  // Valores primitivos: o efeito só roda de novo quando um deles muda, não a
  // cada snapshot novo.
  const locked = $derived(snap.locked);
  const enabled = $derived(snap.settings.usageTracking);
  const key = $derived(
    [snap.mode, snap.settings.mode, snap.services.map((s) => `${s.id}:${s.context ?? ""}`).join(",")].join("|"),
  );

  $effect(() => {
    void key;
    if (locked || (home && !enabled)) {
      view = null;
      return;
    }
    let live = true;
    api
      .getUsage()
      .then((v) => live && (view = v))
      .catch(() => live && (view = null));
    return () => (live = false);
  });

  const rows = $derived(
    (view?.[period] ?? [])
      .map((r) => ({ ...r, service: snap.services.find((s) => s.id === r.id) }))
      .filter((r) => r.service !== undefined && r.secs > 0),
  );
  const max = $derived(Math.max(1, ...rows.map((r) => r.secs)));
  const any = $derived(!!view && (view.today.length > 0 || view.week.length > 0));

  function duration(secs: number): string {
    const min = Math.floor(secs / 60);
    if (min < 1) return t("menos de 1 min");
    const h = Math.floor(min / 60);
    const m = min % 60;
    if (!h) return t("{m} min", { m });
    return m ? t("{h} h {m} min", { h, m }) : t("{h} h", { h });
  }

  async function clear() {
    clearing = true;
    try {
      await api.clearUsage();
      view = { today: [], week: [] };
    } catch (err) {
      onerror?.(err);
    } finally {
      clearing = false;
    }
  }
</script>

{#snippet periods()}
  <div class="segmented" role="group" aria-label={t("Período do tempo de uso")}>
    <button aria-pressed={period === "today"} onclick={() => (period = "today")}>
      {t("Hoje")}
    </button>
    <button aria-pressed={period === "week"} onclick={() => (period = "week")}>
      {t("7 dias")}
    </button>
  </div>
{/snippet}

{#snippet list()}
  {#if rows.length}
    <ul class="usage">
      {#each rows as r (r.id)}
        <li>
          <ServiceAvatar service={r.service!} size={22} dimmed={!r.service!.loaded} />
          <span class="name" title={r.service!.name}>{r.service!.name}</span>
          <span class="bar" aria-hidden="true">
            <span style:width="{(r.secs / max) * 100}%" style:background={r.service!.color ?? "var(--accent)"}></span>
          </span>
          <span class="time">{duration(r.secs)}</span>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="empty">{period === "today" ? t("Nenhum tempo registrado hoje.") : t("Nenhum tempo registrado nos últimos 7 dias.")}</p>
  {/if}
{/snippet}

{#if home}
  {#if any}
    <section class="card block" aria-labelledby="usage-title">
      <div class="head">
        <h2 id="usage-title"><Hourglass size={18} /> {t("Tempo de uso")}</h2>
        {@render periods()}
      </div>
      {@render list()}
    </section>
  {/if}
{:else if view}
  <div class="settings-list">
    <div class="head">
      {@render periods()}
      <button class="btn small" disabled={clearing} onclick={clear}>{t("Apagar histórico")}</button>
    </div>
    {@render list()}
  </div>
{/if}

<style>
  .block {
    padding: 20px 22px 12px;
    margin-bottom: 20px;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
    margin-bottom: 8px;
  }

  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    font-size: 18px;
    font-weight: 550;
  }

  .settings-list {
    padding: 4px 0 14px;
  }

  .segmented {
    display: inline-flex;
    flex: none;
    padding: 3px;
    gap: 2px;
    border-radius: 10px;
    background: var(--bg-hover);
  }

  .segmented button {
    height: 26px;
    padding: 0 12px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text-muted);
    font-size: 13px;
  }

  .segmented button[aria-pressed="true"] {
    background: var(--bg);
    color: var(--text);
    box-shadow: 0 1px 2px rgb(0 0 0 / 0.08);
  }

  .usage {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .usage li {
    display: grid;
    grid-template-columns: auto minmax(0, 10rem) 1fr auto;
    align-items: center;
    gap: 10px;
    padding: 7px 0;
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .bar {
    height: 8px;
    border-radius: 4px;
    background: var(--bg-hover);
    overflow: hidden;
  }

  .bar span {
    display: block;
    height: 100%;
    min-width: 4px;
    border-radius: 4px;
  }

  .time {
    font-variant-numeric: tabular-nums;
    color: var(--text-muted);
    font-size: 13px;
    white-space: nowrap;
  }

  .empty {
    margin: 4px 0 8px;
    color: var(--text-muted);
    font-size: 13px;
  }

  @media (max-width: 520px) {
    .usage li {
      grid-template-columns: auto 1fr auto;
    }

    .bar {
      grid-column: 1 / -1;
      grid-row: 2;
    }
  }
</style>
