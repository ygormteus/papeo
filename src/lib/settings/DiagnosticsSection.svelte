<script lang="ts">
  import { t } from "../i18n.svelte";
  import { KIND_META, PROBE_LABEL, PROBE_STATE_LABEL, api, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { Activity } from "@lucide/svelte";
  import Switch from "../Switch.svelte";
  import DiagnosticDialog from "../DiagnosticDialog.svelte";

  let { snap, run }: { snap: Snapshot; run: Run } = $props();
  const settings = $derived(snap.settings);

  // Diagnóstico dos sites (spec 14): contas abertas com pontos relatados.
  const probed = $derived(snap.services.filter((s) => s.loaded && s.probes?.length));
  // Copiar diagnóstico (spec 48): a pré-visualização abre por cima.
  let diagnosticOpen = $state(false);
</script>

<section class="card sset" aria-labelledby="s-diagnostics">
  <h2 id="s-diagnostics"><Activity size={18} /> {t("Diagnóstico dos sites")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Modo de diagnóstico")}</span>
      <span class="hint">
        {t("Avisa na barra do topo quando o Papeo deixa de encontrar no site de uma conta o que a resposta rápida, o contador ou a busca usam (sinal de que o site mudou). Mesmo desligado, a resposta rápida some sozinha da conta enquanto o site estiver assim.")}
      </span>
    </div>
    <Switch
      checked={settings.diagnostics}
      label={t("Modo de diagnóstico")}
      onchange={(v) => run(api.setPreferences({ diagnostics: v }))}
    />
  </div>
  {#if probed.length}
    {#each probed as s (s.id)}
      <div class="row stack probes">
        <span class="label">{s.name} <span class="hint">· {t(KIND_META[s.kind].label)}</span></span>
        <ul>
          {#each s.probes ?? [] as p (p.probe)}
            <li class={p.state}>
              <span>{t(PROBE_LABEL[p.probe])}</span>
              <span class="state">{t(PROBE_STATE_LABEL[p.state])}</span>
            </li>
          {/each}
        </ul>
      </div>
    {/each}
  {:else}
    <p class="hint probes-empty">{t("Nenhuma conta aberta com pontos verificáveis (eles aparecem 30 s depois de a conta carregar).")}</p>
  {/if}
  <div class="row">
    <div class="text">
      <span class="label">{t("Copiar diagnóstico")}</span>
      <span class="hint">
        {t("Para relatar um problema: versão, sistema, preferências e o estado de cada conta, sem nomes, endereços nem caminhos. Você confere o texto antes de copiar.")}
      </span>
    </div>
    <button class="btn" onclick={() => (diagnosticOpen = true)}>{t("Copiar diagnóstico")}</button>
  </div>
</section>

{#if diagnosticOpen && !snap.locked}
  <DiagnosticDialog onclose={() => (diagnosticOpen = false)} />
{/if}

<style>
  .probes ul {
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
    display: grid;
    gap: 4px;
  }
  .probes li {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    font-size: 13px;
  }
  .probes .state {
    color: var(--text-muted);
  }
  .probes li.found .state {
    color: var(--success-text);
  }
  .probes li.broken .state,
  .probes li.missing .state {
    color: var(--danger);
    font-weight: 600;
  }
  .probes-empty {
    margin: 4px 0 8px;
  }
</style>
