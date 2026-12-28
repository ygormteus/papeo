<script lang="ts">
  import { onMount } from "svelte";
  import { RotateCw } from "@lucide/svelte";
  import { t, locale } from "../i18n.svelte";
  import { api, onMailScheduled, onMailOutbox, type MailReview, type ServiceView } from "../api";
  import { accountLabel } from "./hub";

  let { mail, select }: { mail: ServiceView[]; select: (id: string) => void } = $props();
  let reviews = $state.raw<Record<string, MailReview>>({});
  let failures = $state<Record<string, string>>({});
  const seq = new Map<string, number>();
  const labels = $derived({
    waiting: t("Agendado"),
    sending: t("Enviando"),
    failed: t("Falhou"),
    late: t("Atrasado"),
    maybeSent: t("Envio incerto"),
    accountChanged: t("Conta alterada"),
    held: t("Aguardando envio"),
    returned: t("Devolvido ao editor"),
  });
  let account = $state("");
  let stateFilter = $state("");
  const all = $derived(
    mail.flatMap((s) => {
      const r = reviews[s.id];
      if (!r) return [];
      return [
        ...r.waiting.map((x) => ({ s, key: x.holdId, title: x.subject, state: "held" as const, at: 0 })),
        ...r.returned.map((x) => ({
          s,
          key: x.holdId,
          title: x.subject,
          state: x.maybeSent ? ("maybeSent" as const) : x.failed ? ("failed" as const) : ("returned" as const),
          at: 0,
        })),
        ...r.scheduled.map((x) => ({ s, key: x.schedId, title: x.subject, state: x.state, at: x.at })),
      ];
    }),
  );
  const list = $derived(
    all.filter((r) => (!account || r.s.id === account) && (!stateFilter || r.state === stateFilter)),
  );
  async function load(s: ServiceView) {
    const n = (seq.get(s.id) ?? 0) + 1;
    seq.set(s.id, n);
    try {
      const r = await api.centralReview(s);
      if (seq.get(s.id) !== n) return;
      reviews = { ...reviews, [s.id]: r };
      delete failures[s.id];
    } catch (e) {
      if (seq.get(s.id) === n) failures[s.id] = String(e);
    }
  }
  const refresh = async () => {
    for (const s of mail) {
      if (!live) break;
      await load(s);
    }
  };
  let live = true;
  onMount(() => {
    const reload = (id: string) => {
      const s = mail.find((s) => s.id === id);
      if (s && live) void load(s);
    };
    const listeners = [onMailScheduled(reload), onMailOutbox(reload)];
    void refresh();
    return () => {
      live = false;
      seq.clear();
      for (const pending of listeners) void pending.then((f) => f());
    };
  });
</script>

<div class="stack">
  <div class="line spread">
    <h3>{t("Envios")}</h3>
    <button class="btn" onclick={refresh}><RotateCw size={14} />{t("Atualizar")}</button>
  </div>
  <small>{t("Revise pendências no leitor de cada conta. A central nunca reenvia uma mensagem.")}</small>
  <div class="line">
    <select class="input" aria-label={t("Conta de e-mail")} bind:value={account}>
      <option value="">{t("Todas as contas")}</option>
      {#each mail as s (s.id)}<option value={s.id}>{accountLabel(s)}</option>{/each}
    </select>
    <select class="input" aria-label={t("Situação do envio")} bind:value={stateFilter}>
      <option value="">{t("Todas as situações")}</option>
      {#each Object.entries(labels) as [value, label]}<option {value}>{label}</option>{/each}
    </select>
  </div>
  {#each mail as s (s.id)}
    {#if failures[s.id]}<div class="notice" role="alert">{accountLabel(s)} · {failures[s.id]}</div>{/if}
  {/each}
  {#each list as r (JSON.stringify([r.s.id, r.key, r.state]))}
    <div class="box">
      <div class="line">
        <span class="meta grow">{accountLabel(r.s)}</span><span class="flag">{labels[r.state]}</span>
      </div>
      <h4>{r.title || t("(sem assunto)")}</h4>
      {#if r.at}<small
          >{new Date(r.at * 1000).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" })}</small
        >{/if}
      {#if r.state === "maybeSent"}<p class="notice">
          {t("O servidor pode ter recebido a mensagem. Confira em Enviados antes de tentar novamente.")}
        </p>{/if}
      <div><button class="btn" onclick={() => select(r.s.id)}>{t("Abrir no leitor")}</button></div>
    </div>
  {:else}
    <div class="empty">
      {mail.some((s) => !reviews[s.id] && !failures[s.id])
        ? t("Carregando…")
        : account || stateFilter
          ? t("Nenhum envio corresponde aos filtros.")
          : t("Nenhum envio pendente nas contas consultadas.")}
    </div>
  {/each}
</div>
