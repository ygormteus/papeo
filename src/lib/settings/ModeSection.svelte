<script lang="ts">
  import { t, tk } from "../i18n.svelte";
  import { MODE_CHOICE_OPTIONS, api, formatClock, modKey, parseClock, type ModeChoice, type Snapshot, type WorkHours } from "../api";
  import type { Run } from "./types";
  import { Briefcase } from "@lucide/svelte";
  import Switch from "../Switch.svelte";

  let { snap, run }: { snap: Snapshot; run: Run } = $props();
  const settings = $derived(snap.settings);

  const WEEKDAYS = [
    { day: 1, label: tk("Segunda") },
    { day: 2, label: tk("Terça") },
    { day: 3, label: tk("Quarta") },
    { day: 4, label: tk("Quinta") },
    { day: 5, label: tk("Sexta") },
    { day: 6, label: tk("Sábado") },
    { day: 0, label: tk("Domingo") },
  ];

  const marked = $derived(snap.services.filter((s) => s.context).length);

  function setSchedule(mode: ModeChoice, change: Partial<WorkHours> = {}) {
    run(api.setModeSchedule(mode, { ...settings.workHours, ...change }));
  }

  function toggleDay(day: number) {
    const days = settings.workHours.days.includes(day)
      ? settings.workHours.days.filter((d) => d !== day)
      : [...settings.workHours.days, day];
    setSchedule(settings.mode, { days });
  }

  function workClock(which: "start" | "end", value: string) {
    const minutes = parseClock(value);
    if (minutes !== null) setSchedule(settings.mode, { [which]: minutes });
  }
</script>

<section class="card sset" aria-labelledby="s-mode">
  <h2 id="s-mode"><Briefcase size={18} /> {t("Trabalho e pessoal")}</h2>

  <div class="row">
    <div class="text">
      <span class="label">{t("Contas mostradas")}</span>
      <span class="hint">
        {#if marked === 0}
          {t("Marque cada conta como Trabalho ou Pessoal em Personalizar (botão direito na conta). Contas sem marcação aparecem sempre.")}
        {:else}
          {t("Fora do modo, a conta some da barra, não notifica e não entra nos contadores.")}
          {settings.mode === "auto" ? t("No expediente, só trabalho; fora dele, só pessoal.") : ""}
        {/if}
      </span>
    </div>
    <select
      class="input select"
      aria-label={t("Contas mostradas")}
      value={settings.mode}
      onchange={(e) => setSchedule(e.currentTarget.value as ModeChoice)}
    >
      {#each MODE_CHOICE_OPTIONS as option (option.value)}
        <option value={option.value}>{t(option.label)}</option>
      {/each}
    </select>
  </div>

  {#if settings.mode === "auto"}
    <div class="row">
      <div class="text">
        <span class="label">{t("Expediente")}</span>
        <span class="hint">
          {t("{tecla}⇧M ou o seletor da barra lateral trocam o modo até o expediente começar ou terminar.", { tecla: modKey })}
        </span>
      </div>
      <div class="choices wrap">
        <div class="days" role="group" aria-label={t("Dias de trabalho")}>
          {#each WEEKDAYS as d (d.day)}
            <button
              class="day"
              class:on={settings.workHours.days.includes(d.day)}
              aria-pressed={settings.workHours.days.includes(d.day)}
              aria-label={t(d.label)}
              title={t(d.label)}
              onclick={() => toggleDay(d.day)}
            >
              {t(d.label).charAt(0)}
            </button>
          {/each}
        </div>
        <input
          type="time"
          class="input time"
          aria-label={t("Início do expediente")}
          value={formatClock(settings.workHours.start)}
          onchange={(e) => workClock("start", e.currentTarget.value)}
        />
        <span class="muted">{t("até")}</span>
        <input
          type="time"
          class="input time"
          aria-label={t("Fim do expediente")}
          value={formatClock(settings.workHours.end)}
          onchange={(e) => workClock("end", e.currentTarget.value)}
        />
      </div>
    </div>
  {/if}

  <div class="row">
    <div class="text">
      <span class="label">{t("Hibernar as contas fora do modo")}</span>
      <span class="hint">{t("Libera memória. Ao voltar para o modo, a conta recarrega quando for aberta.")}</span>
    </div>
    <Switch
      checked={settings.sleepOutsideMode}
      label={t("Hibernar as contas fora do modo")}
      onchange={(v) => run(api.setPreferences({ sleepOutsideMode: v }))}
    />
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Moldura com a cor da conta")}</span>
      <span class="hint">
        {t("Contorna o site aberto com a cor da conta quando ela tem cor própria, está marcada como Trabalho ou Pessoal, ou há outra conta do mesmo serviço. Ajuda a não responder pela conta errada.")}
      </span>
    </div>
    <Switch
      checked={settings.accountFrame}
      label={t("Moldura com a cor da conta")}
      onchange={(v) => run(api.setPreferences({ accountFrame: v }))}
    />
  </div>
</section>

<style>
  .choices.wrap {
    flex: 0 1 auto;
    flex-wrap: wrap;
    justify-content: flex-end;
  }

  .days {
    display: inline-flex;
    gap: 3px;
  }

  .day {
    width: 30px;
    height: 30px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text-muted);
    font-size: 12.5px;
  }

  .day.on {
    border-color: var(--text);
    background: var(--text);
    color: var(--bg);
    font-weight: 600;
  }
</style>
