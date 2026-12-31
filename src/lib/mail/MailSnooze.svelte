<script lang="ts">
  // Escolha da hora em que um e-mail adiado volta (spec 68).
  import { AlarmClock } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { errorMessage } from "../api";
  import { badSnooze, snoozeTimes } from "../communication/snooze";
  import { locale, t, tk } from "../i18n.svelte";
  import { dateKey, fromInputs } from "../tasks";

  let {
    subject,
    onsnooze,
    onclose,
  }: {
    subject: string;
    /** Milissegundos Unix. Erro: a mensagem continua na lista. */
    onsnooze: (at: number) => Promise<void>;
    onclose: () => void;
  } = $props();

  const times = snoozeTimes(new Date());
  let date = $state(dateKey(new Date(times[times.length - 1].at)));
  let time = $state("08:00");
  let busy = $state(false);
  let error = $state("");
  const label = (at: number) => new Date(at).toLocaleString(locale(), { weekday: "short", hour: "2-digit", minute: "2-digit" });

  async function pick(at: number | null) {
    if (busy) return;
    const bad = at === null ? tk("Escolha a data e a hora.") : badSnooze(at, Date.now());
    if (bad || at === null) {
      error = t(bad ?? "");
      return;
    }
    busy = true;
    error = "";
    try {
      await onsnooze(at);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
    }
  }
</script>

<Modal label={t("Adiar e-mail")} width={420} {onclose}>
  <h2>{t("Adiar e-mail")}</h2>
  <p class="subject">{subject}</p>
  <div class="quick">
    {#each times as q (q.at)}
      <button class="btn" disabled={busy} onclick={() => pick(q.at)}><AlarmClock size={15} /> <span>{t(q.label)}</span> <small>{label(q.at)}</small></button>
    {/each}
  </div>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      const at = fromInputs(date, time);
      void pick(at === null ? null : at * 1000);
    }}
  >
    <input class="input" type="date" bind:value={date} aria-label={t("Data da volta")} />
    <input class="input" type="time" bind:value={time} aria-label={t("Hora da volta")} />
    <button class="btn btn-primary" disabled={busy}>{t("Adiar")}</button>
  </form>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="note">{t("O e-mail some da lista do Papeo e volta ao topo na hora marcada, com o Papeo aberto. No servidor nada muda.")}</p>
  <div class="actions"><button class="btn" onclick={onclose}>{t("Cancelar")}</button></div>
</Modal>

<style>
  h2 {
    margin: 0 0 4px;
    font-size: 18px;
    font-weight: 600;
  }
  p {
    margin: 0;
  }
  .subject {
    overflow-wrap: anywhere;
    color: var(--text-muted);
    font-size: 13px;
  }
  .quick {
    display: grid;
    gap: 6px;
    margin: 14px 0;
  }
  .quick .btn {
    justify-content: flex-start;
  }
  .quick span {
    flex: 1;
    text-align: left;
  }
  .quick small {
    color: var(--text-muted);
  }
  form {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  form .input {
    flex: 1 1 120px;
    min-width: 0;
  }
  .error {
    margin-top: 8px;
    color: var(--danger);
    font-size: 13px;
  }
  .note {
    margin-top: 12px;
    color: var(--text-muted);
    font-size: 12px;
    line-height: 1.45;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    margin-top: 14px;
  }
</style>
