<script lang="ts">
  import { t } from "../i18n.svelte";
  import { api, updateLabel, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { RefreshCw } from "@lucide/svelte";
  import Switch from "../Switch.svelte";
  import { notesHistory } from "../bundledNotes";

  let {
    snap,
    run,
    onnotes,
  }: {
    snap: Snapshot;
    run: Run;
    onnotes: (mode: "available" | "installed") => void;
  } = $props();
  const settings = $derived(snap.settings);

  const hasNotes = $derived(notesHistory(snap.appVersion).length > 0);
</script>

<section class="card sset" aria-labelledby="s-updates">
  <h2 id="s-updates"><RefreshCw size={18} /> {t("Atualizações")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Verificar atualizações")}</span>
      <span class="hint">
        {t("A cada 2 horas, o Papeo consulta o GitHub (que vê o seu endereço IP). A instalação só acontece quando você clica.")}
      </span>
    </div>
    <Switch
      checked={settings.updates.check}
      label={t("Verificar atualizações")}
      onchange={(v) => run(api.setUpdates(v))}
    />
  </div>

  <div class="row">
    <div class="text">
      <span class="label">Papeo {snap.appVersion}</span>
      {#if updateLabel(snap.update)}
        <span class="hint" role="status">{updateLabel(snap.update)}</span>
      {/if}
      {#if snap.update.state === "available" && snap.update.notes}
        <button class="inline-link" onclick={() => onnotes("available")}>
          {t("Ver o que mudou e as versões anteriores")}
        </button>
      {:else if hasNotes}
        <button class="inline-link" onclick={() => onnotes("installed")}>{t("Histórico de versões")}</button>
      {/if}
    </div>
    {#if snap.update.state === "available"}
      <button class="btn btn-primary" onclick={() => run(api.installUpdate())}>{t("Atualizar e reiniciar")}</button>
    {:else}
      <button
        class="btn"
        onclick={() => run(api.checkUpdate())}
        disabled={snap.update.state === "checking" || snap.update.state === "installing"}
      >
        {t("Verificar agora")}
      </button>
    {/if}
  </div>
</section>

<style>
  .inline-link {
    align-self: flex-start;
    margin-top: 2px;
    padding: 0;
    border: none;
    background: none;
    color: var(--accent);
    font-size: 13px;
  }

  .inline-link:hover {
    text-decoration: underline;
  }
</style>
