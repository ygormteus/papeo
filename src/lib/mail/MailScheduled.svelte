<script lang="ts">
  // Pasta virtual "Agendados" do leitor (spec 41, R14–R17): os e-mails na fila
  // local da conta, pela hora, com enviar agora, editar e cancelar.
  import { CalendarClock, CircleAlert, Inbox, PenLine, Send, X } from "@lucide/svelte";
  import { locale, t, tk } from "../i18n.svelte";
  import type { MailScheduled, MailScheduledState } from "../api";

  let {
    items,
    autostart,
    busy,
    onback,
    onsendnow,
    onedit,
    oncancel,
  }: {
    items: MailScheduled[];
    /** O Papeo abre com o sistema (R22). */
    autostart: boolean;
    /** Ação em curso (id do item). */
    busy: string;
    onback: () => void;
    onsendnow: (s: MailScheduled) => void;
    onedit: (s: MailScheduled) => void;
    oncancel: (s: MailScheduled) => void;
  } = $props();

  /** Cancelar pede um segundo clique (R15). */
  let armed = $state<string | null>(null);
  /** Reenviar o que pode já ter saído pede um segundo clique (R10, R11). */
  let resend = $state<string | null>(null);

  const LABEL: Record<MailScheduledState, string> = {
    waiting: tk("Agendado"),
    sending: tk("Enviando…"),
    late: tk("Atrasado"),
    maybeSent: tk("Pode ter sido enviado. Confira em Enviados"),
    failed: tk("Falhou"),
    accountChanged: tk("Conta mudou"),
  };

  function when(at: number) {
    return new Date(at * 1000).toLocaleString(locale(), { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
  }

  function sendNow(s: MailScheduled) {
    if (s.state === "maybeSent" && resend !== s.schedId) {
      resend = s.schedId;
      return;
    }
    resend = null;
    onsendnow(s);
  }

  function cancel(s: MailScheduled) {
    if (armed !== s.schedId) {
      armed = s.schedId;
      return;
    }
    armed = null;
    oncancel(s);
  }
</script>

<section class="list sched" aria-label={t("Agendados")}>
  <header>
    <button class="icon-btn ghost" onclick={onback} aria-label={t("Voltar à Caixa de Entrada")} title={t("Voltar à Caixa de Entrada")}>
      <Inbox size={15} />
    </button>
    <h2><CalendarClock size={16} /> {t("Agendados")}</h2>
  </header>
  <p class="note" class:warn={!autostart}>
    {#if !autostart}<CircleAlert size={13} />{/if}
    {autostart
      ? t("O Papeo precisa estar aberto na hora do envio.")
      : t("O Papeo precisa estar aberto na hora do envio, e ele não abre sozinho com o computador (Configurações > Sistema).")}
  </p>
  <ul class="items">
    {#each items as s (s.schedId)}
      {@const needs = s.state !== "waiting" && s.state !== "sending"}
      <li class:needs>
        <div class="line">
          <span class="who">{s.to.length ? t("Para: {valor}", { valor: s.to.join(", ") }) : t("(sem destinatário)")}</span>
          <span class="date">{when(s.at)}</span>
        </div>
        <span class="subject">{s.subject || t("(sem assunto)")}</span>
        <span class="state" class:bad={needs}>{t(LABEL[s.state])}{#if s.error} · {s.error}{/if}</span>
        <div class="actions">
          {#if s.state !== "sending"}
            <button class="btn" class:danger={resend === s.schedId} disabled={!!busy} onclick={() => sendNow(s)}>
              <Send size={14} />
              {resend === s.schedId
                ? t("Pode ter saído. Clique de novo para enviar mesmo assim")
                : s.state === "maybeSent" || s.state === "failed"
                  ? t("Enviar de novo")
                  : t("Enviar agora")}
            </button>
            <button class="btn" disabled={!!busy} onclick={() => onedit(s)}><PenLine size={14} /> {t("Editar")}</button>
            <button class="btn" class:danger={armed === s.schedId} disabled={!!busy} onclick={() => cancel(s)}>
              <X size={14} /> {armed === s.schedId ? t("Clique de novo para cancelar") : t("Cancelar")}
            </button>
          {/if}
        </div>
      </li>
    {/each}
  </ul>
</section>

<style>
  .sched {
    display: flex;
    flex-direction: column;
    border-right: 1px solid var(--border);
    min-height: 0;
    min-width: 0;
  }
  header {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 8px 8px 8px;
    border-bottom: 1px solid var(--border);
  }
  h2 {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 14px;
  }
  .note {
    margin: 0;
    display: flex;
    gap: 6px;
    align-items: flex-start;
    padding: 8px 12px;
    font-size: 12px;
    color: var(--text-muted);
    border-bottom: 1px solid var(--border);
  }
  .note.warn {
    color: var(--warn-text);
  }
  .items {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    flex: 1;
  }
  li {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
  }
  li.needs {
    box-shadow: inset 3px 0 0 var(--warn-text);
  }
  .line {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }
  .who {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    color: var(--text-muted);
  }
  .date {
    font-size: 12px;
    font-weight: 600;
    white-space: nowrap;
  }
  .subject {
    font-size: 13.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .state {
    font-size: 12px;
    color: var(--text-faint);
  }
  .state.bad {
    color: var(--warn-text);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 4px;
  }
  .actions .btn {
    padding: 3px 10px;
    font-size: 12.5px;
  }
  .btn.danger {
    color: var(--danger);
    border-color: var(--danger);
  }
</style>
