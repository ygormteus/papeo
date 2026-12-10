<script lang="ts">
  import { t } from "../i18n.svelte";
  import { api, autoUpdateLabel, updateLabel, type Snapshot } from "../api";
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
  // O que a instalação sozinha fará com a versão disponível (R16). O
  // relógio anda sozinho: "a partir de…" vira "quando o computador estiver
  // parado" com a tela aberta.
  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 60_000);
    return () => clearInterval(timer);
  });
  const autoNote = $derived(autoUpdateLabel(snap.update, settings.updates.check && settings.updates.auto, now / 1000));
</script>

<section class="card sset" aria-labelledby="s-updates">
  <h2 id="s-updates"><RefreshCw size={18} /> {t("Atualizações")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Verificar atualizações")}</span>
      <span class="hint">
        {t("A cada 2 horas, o Papeo consulta o GitHub (que vê o seu endereço IP).")}
      </span>
    </div>
    <Switch
      checked={settings.updates.check}
      label={t("Verificar atualizações")}
      onchange={(v) => run(api.setUpdates(v, v && settings.updates.auto))}
    />
  </div>

  <div class="row" class:off={!settings.updates.check}>
    <div class="text">
      <span class="label">{t("Atualizar sozinho")}</span>
      <span class="hint">
        {t("Baixa e instala a versão nova sem você clicar: um dia depois de aparecer e só com o computador parado, sem chamada e sem nada por enviar ou salvar. O Papeo reabre em seguida. Desligado, a instalação só acontece quando você clica.")}
      </span>
    </div>
    <Switch
      checked={settings.updates.check && settings.updates.auto}
      disabled={!settings.updates.check}
      label={t("Atualizar sozinho")}
      onchange={(v) => run(api.setUpdates(settings.updates.check, v))}
    />
  </div>

  <div class="row">
    <div class="text">
      <span class="label">Papeo {snap.appVersion}</span>
      {#if updateLabel(snap.update)}
        <span class="hint" role="status">{updateLabel(snap.update)}</span>
      {/if}
      {#if autoNote}
        <span class="hint">{autoNote}</span>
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
  .off .text {
    opacity: 0.6;
  }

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
