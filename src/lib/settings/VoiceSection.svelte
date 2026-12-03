<script lang="ts">
  import { t } from "../i18n.svelte";
  import { VOICE_OPTIONS, api, isMac, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { Mic } from "@lucide/svelte";

  let { snap, run }: { snap: Snapshot; run: Run } = $props();
  const settings = $derived(snap.settings);
</script>

<section class="card sset" aria-labelledby="s-voice">
  <h2 id="s-voice"><Mic size={18} /> {t("Mensagens de voz")}</h2>
  <div class="row stack">
    <div class="text">
      <span class="label">{t("Gravação de mensagens de voz")}</span>
      <span class="hint">{t("Como o Papeo grava as mensagens de voz do WhatsApp. Chamadas usam sempre a redução do sistema.")}</span>
    </div>
    <div class="voice-options" role="radiogroup" aria-label={t("Gravação de mensagens de voz")}>
      {#each VOICE_OPTIONS as option (option.value)}
        {@const current = isMac || settings.voiceCapture !== "clean" ? settings.voiceCapture : "instant"}
        <label class="voice-option" class:selected={current === option.value}>
          <input
            type="radio"
            name="voice-capture"
            value={option.value}
            checked={current === option.value}
            aria-labelledby="voice-{option.value}"
            aria-describedby="voice-{option.value}-desc"
            onchange={() => run(api.setPreferences({ voiceCapture: option.value }))}
          />
          <span class="voice-text">
            <span class="voice-title">
              <span id="voice-{option.value}">{t(option.label)}</span>
              {#if option.value === "instant"}<span class="badge" aria-hidden="true">{t("Padrão")}</span>{/if}
            </span>
            <span class="hint" id="voice-{option.value}-desc">{t(option.description)}</span>
          </span>
        </label>
      {/each}
    </div>
    {#if isMac}
      <p class="hint voice-tip">
        {t("Dica: durante uma gravação, dá para ligar o Isolamento de voz da Apple em Central de Controle → Modo do microfone.")}
      </p>
    {/if}
  </div>
</section>

<style>
  .voice-options {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 8px;
  }

  .voice-option {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    cursor: pointer;
    transition: border-color 0.15s, background-color 0.15s;
  }

  .voice-option:hover {
    background: var(--bg-hover);
  }

  .voice-option.selected {
    border-color: var(--accent);
  }

  .voice-option:has(input:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .voice-option input {
    flex: none;
    margin: 3px 0 0;
    accent-color: var(--accent);
  }

  .voice-text {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }

  .voice-title {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-weight: 500;
  }

  .badge {
    padding: 1px 6px;
    border-radius: 6px;
    background: var(--bg-hover);
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 500;
  }

  .voice-tip {
    margin: 0;
  }
</style>
