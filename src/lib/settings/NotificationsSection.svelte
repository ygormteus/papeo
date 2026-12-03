<script lang="ts">
  import { t, tk } from "../i18n.svelte";
  import { api, formatClock, parseClock, untilLabel, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { BellOff } from "@lucide/svelte";
  import Switch from "../Switch.svelte";

  let { snap, run }: { snap: Snapshot; run: Run } = $props();
  const settings = $derived(snap.settings);

  const dndManual = $derived((settings.dndUntil ?? 0) > Date.now() / 1000);

  const DND_CHOICES = [
    { minutes: 60, label: tk("1 hora") },
    { minutes: 8 * 60, label: tk("8 horas") },
    { minutes: 0, label: tk("Até eu reativar") },
  ];

  function setQuiet(change: Partial<typeof settings.quietHours>) {
    run(api.setQuietHours({ ...settings.quietHours, ...change }));
  }

  function clockChange(which: "start" | "end", value: string) {
    const minutes = parseClock(value);
    if (minutes !== null) setQuiet({ [which]: minutes });
  }
</script>

<section class="card sset" aria-labelledby="s-notif">
  <h2 id="s-notif"><BellOff size={18} /> {t("Não perturbe")}</h2>

  <div class="row">
    <div class="text">
      <span class="label">{t("Silenciar todas as notificações")}</span>
      <span class="hint">
        {#if dndManual}{t("Ativo {ate}.", { ate: untilLabel(settings.dndUntil) })}{:else}{t("Os contadores continuam atualizando.")}{/if}
      </span>
    </div>
    <div class="choices" role="group" aria-label={t("Duração do não perturbe")}>
      {#if dndManual}
        <button class="btn" onclick={() => run(api.setDnd(null))}>{t("Desativar")}</button>
      {:else}
        {#each DND_CHOICES as choice (choice.minutes)}
          <button class="btn" onclick={() => run(api.setDnd(choice.minutes))}>{t(choice.label)}</button>
        {/each}
      {/if}
    </div>
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Horário silencioso todos os dias")}</span>
      <span class="hint">{t("Sem notificações entre os horários escolhidos.")}</span>
    </div>
    <div class="choices">
      <input
        type="time"
        class="input time"
        aria-label={t("Início do horário silencioso")}
        value={formatClock(settings.quietHours.start)}
        disabled={!settings.quietHours.enabled}
        onchange={(e) => clockChange("start", e.currentTarget.value)}
      />
      <span class="muted">{t("até")}</span>
      <input
        type="time"
        class="input time"
        aria-label={t("Fim do horário silencioso")}
        value={formatClock(settings.quietHours.end)}
        disabled={!settings.quietHours.enabled}
        onchange={(e) => clockChange("end", e.currentTarget.value)}
      />
      <Switch
        checked={settings.quietHours.enabled}
        label={t("Usar horário silencioso")}
        onchange={(enabled) => setQuiet({ enabled })}
      />
    </div>
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Resumo ao sair do silêncio")}</span>
      <span class="hint">
        {t("No fim do não perturbe ou do horário silencioso, uma notificação e um cartão no Início mostram quantas mensagens chegaram em cada conta e de quais conversas. Contas silenciadas sozinhas ficam de fora.")}
      </span>
    </div>
    <Switch
      checked={settings.silenceSummary}
      label={t("Resumo ao sair do silêncio")}
      onchange={(v) => run(api.setPreferences({ silenceSummary: v }))}
    />
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Trocar para a conta da notificação ao voltar")}</span>
      <span class="hint">
        {t("Ao voltar ao Papeo até 20 s depois de uma notificação, mostra a conta que a enviou. Desligado, você continua na conversa em que estava. Clicar na própria notificação sempre abre a conversa dela.")}
      </span>
    </div>
    <Switch
      checked={settings.openOnNotificationFocus}
      label={t("Trocar para a conta da notificação ao voltar")}
      onchange={(v) => run(api.setPreferences({ openOnNotificationFocus: v }))}
    />
  </div>
</section>
