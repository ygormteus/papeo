<script lang="ts">
  import { Plus, Pencil, Check, Trash2, Undo2 } from "@lucide/svelte";
  import { untrack } from "svelte";
  import { t, locale } from "../i18n.svelte";
  import { api, serviceColor, type ServiceView } from "../api";
  import { items, phaseAt, type Phase, type Of } from "./records";
  import { fold, replyTo, type MailHit } from "./mail";
  import { accountLabel, type Boards, type Change, type FollowRequest, type Open, type OpenMail } from "./hub";
  let {
    services,
    active,
    boards,
    hits,
    now,
    busy,
    change,
    follow,
    open,
    openMail,
    onrefresh,
  }: {
    services: ServiceView[];
    active: ServiceView | null;
    boards: Boards;
    hits: MailHit[];
    now: number;
    busy: boolean;
    change: Change;
    follow: FollowRequest;
    open: Open;
    openMail: OpenMail;
    onrefresh: () => void;
  } = $props();
  let show = $state<Phase | "all">("all");
  let query = $state("");
  let serviceId = $state(untrack(() => (active?.inMode ? active.id : services[0].id)));
  let remove = $state("");
  let taskFor = $state("");
  let taskText = $state("");
  let saving = $state(false);
  let taskError = $state("");
  let taskSaved = $state("");
  async function toOrganizer(key: string) {
    if (saving || !taskText.trim() || key !== taskFor) return;
    saving = true;
    taskError = "";
    try {
      await api.saveTask(null, { text: taskText.trim() });
      taskFor = "";
      taskSaved = key;
    } catch (e) {
      taskError = String(e);
    } finally {
      saving = false;
    }
  }
  const choice = $derived(services.find((s) => s.id === serviceId));
  const labels = $derived({
    all: t("Todas"),
    reply: t("A responder"),
    waiting: t("Aguardando retorno"),
    snoozed: t("Adiadas"),
    done: t("Concluídas"),
  });
  const order = ["reply", "waiting", "snoozed", "done"];
  const all = $derived(
    services
      .flatMap((s) =>
        items(boards[s.id] ?? [], "follow").map((row) => ({
          s,
          row,
          kind: phaseAt(row.data, now),
          key: s.id + "/" + row.key,
          terms: fold([accountLabel(s), row.data.title, row.data.person, ...row.data.labels].join(" ")),
        })),
      )
      .sort(
        (a, b) =>
          order.indexOf(a.kind) - order.indexOf(b.kind) ||
          (a.row.data.due ?? Infinity) - (b.row.data.due ?? Infinity) ||
          b.row.data.created - a.row.data.created,
      ),
  );
  const rows = $derived(
    all.filter((r) => (show === "all" || r.kind === show) && r.terms.includes(fold(query))),
  );
  let limit = $state(60);
  const edit = (s: ServiceView, row: Of<"follow">) =>
    follow({ service: s, existing: row, origin: row.data.origin, title: row.data.title });
  async function toggle(s: ServiceView, row: Of<"follow">) {
    await change(s, {
      ...row,
      data: { ...row.data, state: row.data.state === "done" ? "reply" : "done", due: null },
    });
  }
</script>

<div class="stack">
  <div class="line spread">
    <h3>{t("Pendências")}</h3>
    <small>{t("Somente neste computador")}</small>
  </div>
  <div class="line">
    <select class="input" aria-label={t("Conta da pendência")} bind:value={serviceId}>
      {#each services as s (s.id)}<option value={s.id}>{accountLabel(s)}</option>{/each}
    </select>
    <button
      class="btn btn-primary"
      disabled={!choice || !boards[serviceId]}
      onclick={() => {
        if (choice)
          follow({
            service: choice,
            origin: { kind: "site" },
            title: choice.chat ?? "",
            person: choice.chat ?? "",
          });
      }}><Plus size={15} />{t("Criar pendência")}</button
    >
  </div>
  <div class="line">
    {#each Object.entries(labels) as [id, label]}
      <button
        class="pill"
        aria-pressed={show === id}
        onclick={() => {
          show = id as Phase | "all";
          limit = 60;
        }}
      >
        {label} · {all.filter((r) => id === "all" || r.kind === id).length}
      </button>
    {/each}
  </div>
  <input
    type="search"
    class="input"
    bind:value={query}
    placeholder={t("Buscar pessoa, conta ou etiqueta")}
    aria-label={t("Buscar pessoa, conta ou etiqueta")}
  />
  <small>{t("Ao vencer, itens adiados e em espera voltam para A responder. Concluir só muda a central.")}</small
  >
  {#if all.some((r) => r.row.data.state === "waiting" && r.row.data.origin.kind === "mail")}
    <div class="line">
      <p class="muted grow">
        {t(
          "As sugestões de retorno usam as respostas disponíveis na Entrada e no Arquivo, com referência a um e-mail em Enviados.",
        )}
      </p>
      <button class="btn" onclick={onrefresh}>{t("Ver caixa unificada")}</button>
    </div>
  {/if}
  {#each rows.slice(0, limit) as { s, row, kind, key } (key)}
    {@const d = row.data}
    {@const response = replyTo(s, d, hits)}
    <article class="box">
      <div class="line">
        <span class="dot" style:background={serviceColor(s)}></span>
        <span class="meta grow">{accountLabel(s)}</span>
        <span class="flag">{labels[kind]}</span>
      </div>
      <button class="open" onclick={() => open(s, d.origin, d.title)}>
        <strong>{d.title}</strong>
        {#if d.person && d.person !== d.title}<span class="meta">{d.person}</span>{/if}
        {#if d.due}<span class:late={d.due <= now}
            >{new Date(d.due).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" })}</span
          >{/if}
      </button>
      {#if response}
        <button class="btn" onclick={() => openMail(response)}
          >{t("Possível resposta de {pessoa}", { pessoa: response.message.from.email })}</button
        >
      {/if}
      <div class="line">
        {#each d.labels as tag (tag)}<button class="tag" onclick={() => (query = tag)}>{tag}</button>{/each}
        <span class="edge"></span>
        <button
          class="btn"
          disabled={busy || saving}
          onclick={() => {
            taskFor = key;
            taskText = d.title.slice(0, 500);
            taskError = "";
            taskSaved = "";
          }}>{t("Criar tarefa")}</button
        >
        <button class="btn" disabled={busy} onclick={() => edit(s, row)}
          ><Pencil size={14} />{t("Editar")}</button
        >
        <button class="btn" disabled={busy} onclick={() => toggle(s, row)}>
          {#if kind === "done"}<Undo2 size={14} />{t("Reabrir")}{:else}<Check size={14} />{t("Concluir")}{/if}
        </button>
        <button
          class="icon-btn"
          disabled={busy}
          aria-label={t("Remover pendência")}
          onclick={() => (remove = key)}><Trash2 size={15} /></button
        >
      </div>
      {#if taskFor === key}
        <small>{t("O texto revisado vira uma tarefa independente. O Organizador pode sincronizá-la.")}</small>
        <div class="line">
          <input
            class="input"
            maxlength="500"
            aria-label={t("Texto da tarefa")}
            disabled={saving}
            bind:value={taskText}
          />
          <button class="btn" disabled={saving} onclick={() => (taskFor = "")}>{t("Cancelar")}</button>
          <button class="btn btn-primary" disabled={saving || !taskText.trim()} onclick={() => toOrganizer(key)}
            >{t("Salvar tarefa")}</button
          >
        </div>
        {#if taskError}<p role="alert">{taskError}</p>{/if}
      {:else if taskSaved === key}<small role="status">{t("Tarefa criada.")}</small>{/if}
      {#if remove === key}
        <div class="line">
          <span class="grow">{t("Remover apenas esta pendência?")}</span>
          <button class="btn" onclick={() => (remove = "")}>{t("Cancelar")}</button>
          <button class="btn btn-danger" disabled={busy} onclick={() => change(s, row, true)}
            >{t("Remover")}</button
          >
        </div>
      {/if}
    </article>
  {:else}
    <div class="empty">
      {t("Nenhuma pendência nesta seleção. Crie uma aqui ou a partir de uma conversa no leitor.")}
    </div>
  {/each}
  {#if rows.length > limit}<button class="btn" onclick={() => (limit += 60)}>{t("Mostrar mais")}</button>{/if}
</div>

<style>
  .late {
    color: var(--danger);
  }
  .box {
    background: var(--bg);
  }
</style>
