<script lang="ts">
  import { onMount } from "svelte";
  import { Clock3, X } from "@lucide/svelte";
  import { api, type ServiceView } from "../api";
  import { t } from "../i18n.svelte";
  import Modal from "../Modal.svelte";
  import {
    cleanLabel,
    createItem,
    equalOrigin,
    items,
    labelList,
    type Origin,
    type Of,
    type Phase,
    type Item,
  } from "./records";

  let {
    service,
    origin,
    title,
    person = "",
    initial = "reply",
    existing,
    onclose,
    onsaved,
  }: {
    service: ServiceView;
    origin: Origin;
    title: string;
    person?: string;
    initial?: Phase;
    existing?: Of<"follow">;
    onclose: () => void;
    onsaved?: (rows: Item[]) => void;
  } = $props();
  let current = $state<Of<"follow"> | undefined>();
  let subject = $state("");
  let address = $state("");
  let phase = $state<Phase>("reply");
  let date = $state("");
  let labels = $state("");
  let error = $state("");
  let ready = $state(false);
  let busy = $state(false);
  const heading = $derived(current ? t("Editar pendência") : t("Criar pendência"));
  const due = $derived(date ? new Date(date).getTime() : null);

  function local(epoch: number) {
    const d = new Date(epoch);
    return new Date(epoch - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
  }
  function fill(row: Of<"follow"> | undefined) {
    current = row;
    const data = row?.data;
    phase = data?.state ?? initial;
    subject = data?.title ?? cleanLabel(title).slice(0, 240);
    address = data?.person ?? cleanLabel(person).slice(0, 124);
    date = data?.due ? local(data.due) : "";
    labels = data?.labels.join(", ") ?? "";
    ready = true;
  }
  onMount(() => {
    if (existing) fill(existing);
    else
      api
        .centralList(service)
        .then((rows) =>
          fill(
            items(rows, "follow").find(
              (row) => row.data.state !== "done" && equalOrigin(row.data.origin, origin),
            ),
          ),
        )
        .catch((e) => (error = String(e)));
  });
  function tomorrow() {
    const d = new Date();
    d.setDate(d.getDate() + 1);
    d.setHours(9, 0, 0, 0);
    return local(d.getTime());
  }
  async function save() {
    if (busy || !ready || !subject.trim()) return;
    if (
      (phase === "snoozed" && !due) ||
      (phase !== "done" && due != null && (due <= Date.now() || !Number.isFinite(due)))
    ) {
      error = t("Escolha um horário no futuro.");
      return;
    }
    const tags = labelList(labels);
    if (tags.length > 12 || tags.some((v) => new TextEncoder().encode(v).length > 96)) {
      error = t("Use até 12 etiquetas curtas, separadas por vírgula.");
      return;
    }
    busy = true;
    try {
      const item =
        current ??
        createItem({
          kind: "follow",
          origin,
          created: Date.now(),
          title: "",
          person: "",
          state: phase,
          labels: [],
          due: null,
        });
      const rows = await api.centralChange(service, {
        ...item,
        data: {
          ...item.data,
          title: cleanLabel(subject),
          person: cleanLabel(address),
          labels: tags,
          state: phase,
          due: phase === "done" ? null : due,
        },
      });
      onsaved?.(rows);
      onclose();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal label={heading} width={460} {onclose}>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <header>
      <Clock3 size={18} />
      <h2>{heading}</h2>
      <button class="icon-btn" type="button" aria-label={t("Fechar")} onclick={onclose}><X size={16} /></button>
    </header>
    <p>{service.name} {service.mail ? "· " + service.mail.user : ""}</p>
    {#if ready}
      <label class="field"
        >{t("Assunto da pendência")}<input class="input" required maxlength="240" bind:value={subject} /></label
      >
      <label class="field"
        >{t("Pessoa ou grupo")}<input class="input" maxlength="124" bind:value={address} /></label
      >
      <label class="field"
        >{t("Situação")}<select class="input" bind:value={phase}>
          <option value="reply">{t("A responder")}</option>
          <option value="waiting">{t("Aguardando retorno")}</option>
          <option value="snoozed">{t("Adiada")}</option>
          <option value="done">{t("Concluída")}</option>
        </select></label
      >
      {#if phase !== "done"}
        <label class="field"
          >{phase === "snoozed" ? t("Voltar em") : t("Lembrar em (opcional)")}
          <input class="input" type="datetime-local" required={phase === "snoozed"} bind:value={date} />
        </label>
        <div class="buttons">
          <button type="button" class="btn" onclick={() => (date = local(Date.now() + 3600000))}
            >{t("Em uma hora")}</button
          >
          <button type="button" class="btn" onclick={() => (date = tomorrow())}>{t("Amanhã às 9h")}</button>
          <button type="button" class="btn" onclick={() => (date = "")}>{t("Limpar")}</button>
        </div>
      {/if}
      <label class="field"
        >{t("Etiquetas separadas por vírgula")}<input
          class="input"
          maxlength="300"
          bind:value={labels}
        /></label
      >
      <p>
        {origin.kind === "site"
          ? t("Pendência manual. O site não compartilha a conversa com a central.")
          : t("Fica neste computador. Salvar não envia mensagens nem muda o original.")}
      </p>
      {#if phase === "waiting" && origin.kind === "mail"}
        <p>{t("Em Enviados, a central procura respostas com referência à mensagem nas listas atualizadas.")}</p>
      {/if}
      <button type="submit" class="btn btn-primary" disabled={busy || !subject.trim()}
        >{t("Salvar pendência")}</button
      >
    {/if}
    {#if error}<p role="alert">{error}</p>{/if}
  </form>
</Modal>

<style>
  form {
    display: grid;
    gap: 12px;
    grid-template-columns: minmax(0, 1fr);
  }
  h2 {
    margin: 0;
    font-size: 17px;
    flex: 1;
  }
  header,
  .buttons {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .buttons .btn {
    font-size: 12px;
    height: 28px;
    padding: 0 8px;
  }
  p {
    margin: 0;
    color: var(--text-muted);
    font-size: 12px;
    overflow-wrap: anywhere;
    line-height: 1.45;
  }
  [role="alert"] {
    color: var(--danger);
  }
  .input {
    min-width: 0;
    width: 100%;
  }
</style>
