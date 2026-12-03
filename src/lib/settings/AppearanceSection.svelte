<script lang="ts">
  import { t } from "../i18n.svelte";
  import { THEME_OPTIONS, api, type Language, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { Palette } from "@lucide/svelte";
  import HomeCustomize from "../HomeCustomize.svelte";

  let { snap, run }: { snap: Snapshot; run: Run } = $props();
  const settings = $derived(snap.settings);

  let customizingHome = $state(false);
  // "Português" e "English" ficam cada um no seu idioma (sem tradução).
  const LANGUAGE_OPTIONS: { value: Language; label: string }[] = [
    { value: "system", label: "" },
    { value: "pt", label: "Português" },
    { value: "en", label: "English" },
  ];
</script>

<section class="card sset" aria-labelledby="s-look">
  <h2 id="s-look"><Palette size={18} /> {t("Aparência")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Tema")}</span>
      <span class="hint">
        {t("OLED usa preto puro: economiza bateria em telas OLED. WhatsApp e Telegram acompanham o claro/escuro quando estão no tema do sistema.")}
      </span>
    </div>
    <div class="segmented" role="radiogroup" aria-label={t("Tema")}>
      {#each THEME_OPTIONS as option (option.value)}
        <button
          role="radio"
          aria-checked={settings.appearance === option.value}
          class:selected={settings.appearance === option.value}
          onclick={() => run(api.setAppearance(option.value))}
        >
          {t(option.label)}
        </button>
      {/each}
    </div>
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Idioma")}</span>
      <span class="hint">{t("Idioma da interface do Papeo. Os sites continuam no idioma deles.")}</span>
    </div>
    <div class="segmented" role="radiogroup" aria-label={t("Idioma")}>
      {#each LANGUAGE_OPTIONS as option (option.value)}
        <button
          role="radio"
          aria-checked={settings.language === option.value}
          class:selected={settings.language === option.value}
          onclick={() => run(api.setPreferences({ language: option.value }))}
        >
          {option.label ? option.label : t("Sistema")}
        </button>
      {/each}
    </div>
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Início")}</span>
      <span class="hint">{t("Escolha os cartões da tela inicial e a ordem deles.")}</span>
    </div>
    <button class="btn small" onclick={() => (customizingHome = true)}>{t("Personalizar…")}</button>
  </div>
</section>
{#if customizingHome}<HomeCustomize {snap} {run} onclose={() => (customizingHome = false)} />{/if}
