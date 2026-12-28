<script lang="ts">
  import { getWindowLock } from "./windowLock";
  import { onDestroy, onMount, tick } from "svelte";
  import { Check, Copy, Cpu, LoaderCircle, X } from "@lucide/svelte";
  import { api, type ServiceView } from "../api";
  import { t, locale } from "../i18n.svelte";
  import Modal from "../Modal.svelte";
  import { type Ask, type Operation, type Target, type Model, MAX_INPUT, cleanTask } from "./assist";
  import type { Origin } from "./records";
  import { matchesScope, scopeOf } from "./records";

  let {
    service,
    origin,
    initial,
    insert,
    onclose,
  }: {
    service: ServiceView;
    origin: Origin;
    initial: string;
    insert?: (value: string) => void;
    onclose: () => void;
  } = $props();

  let consent = $state(false);
  let excerpt = $state("");
  let models = $state.raw<Model[]>([]);
  let chosen = $state("");
  let operation = $state<Operation>("summary");
  let language = $state<Target>("pt");
  let ticket = $state("");
  let output = $state("");
  let resultArea = $state<HTMLTextAreaElement>();
  let limited = $state(false);
  let status = $state("");
  let error = $state("");
  let saving = $state(false);
  let saved = $state<string[]>([]);
  let task = $state("");
  let source: ServiceView;
  let from: Origin;
  let live = true;
  const locked = getWindowLock();
  function canUse() {
    return (
      live &&
      !locked() &&
      consent &&
      !!source &&
      matchesScope(service, scopeOf(source)) &&
      JSON.stringify(from) === JSON.stringify(origin)
    );
  }
  const model = $derived(models.find((m) => m.name === chosen));
  const busy = $derived(!!ticket);
  const choices = $derived([
    ["summary", t("Resumir")],
    ["reply", t("Sugerir resposta")],
    ["translate", t("Traduzir")],
    ["tasks", t("Identificar tarefas")],
  ] as const);
  const languageNames = $derived({
    pt: t("Português"),
    en: t("Inglês"),
    es: t("Espanhol"),
    fr: t("Francês"),
    de: t("Alemão"),
    it: t("Italiano"),
  });
  const tasks = $derived([...new Set(output.split("\n").map(cleanTask).filter(Boolean))].slice(0, 10));
  onMount(() => {
    excerpt = initial;
    source = $state.snapshot(service);
    from = $state.snapshot(origin);
    language = locale().startsWith("en") ? "en" : "pt";
  });
  function clear() {
    output = "";
    status = "";
    error = "";
    limited = false;
    task = "";
  }
  function cancel() {
    if (!ticket) return;
    const id = ticket;
    ticket = "";
    void api.localAssist(source, from, id, { kind: "cancel" }).catch(() => {});
    status = t("Processamento cancelado.");
  }
  onDestroy(() => {
    live = false;
    cancel();
    consent = false;
    excerpt = "";
    clear();
  });
  async function request(ask: Ask) {
    if (busy || !canUse()) return;
    clear();
    const id = crypto.randomUUID();
    ticket = id;
    try {
      const result = await api.localAssist(source, from, id, ask);
      if (id !== ticket || !canUse()) return;
      if (result.kind === "models") {
        models = result.models;
        chosen = models[0]?.name ?? "";
        if (!chosen)
          error = t("Nenhum modelo de texto local encontrado. Instale um modelo no Ollama fora do Papeo.");
      } else if (result.kind === "result") {
        output = result.text;
        limited = result.limited;
        if (operation === "tasks") task = tasks[0] ?? "";
        await tick();
        resultArea?.scrollIntoView({ block: "nearest" });
      }
    } catch (e) {
      if (live && ticket === id) error = String(e);
    } finally {
      if (ticket === id) ticket = "";
    }
  }
  function generate() {
    if (!model || !excerpt.trim() || excerpt.length > MAX_INPUT) return;
    void request({ kind: "generate", consent, model, operation, language, text: excerpt.trim() });
  }
  async function copy() {
    if (!canUse()) return;
    try {
      await navigator.clipboard.writeText(output);
      status = t("Texto copiado.");
    } catch {
      error = t("Não foi possível copiar. Selecione o texto do resultado.");
    }
  }
  async function saveTask() {
    const text = task.trim();
    if (!text || saving || saved.includes(text) || !canUse()) return;
    saving = true;
    try {
      await api.saveTask(null, { text });
      saved = [...saved, text];
      status = t("Tarefa criada.");
      task = tasks.find((item) => !saved.includes(item)) ?? "";
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
  }
</script>

<Modal
  label={t("Assistente local")}
  width={600}
  onclose={() => {
    cancel();
    onclose();
  }}
>
  <div class="assistant">
    <header>
      <Cpu size={19} />
      <h2>{t("Assistente local")}</h2>
      <button class="icon-btn" onclick={onclose} aria-label={t("Fechar")}><X size={17} /></button>
    </header>
    <p>
      {service.name} · {origin.kind === "mail"
        ? t("Até 6.000 caracteres do e-mail, sem anexos.")
        : t("Até 20 mensagens de texto recentes, sem anexos.")}
    </p>
    <p>
      {t(
        "Revise o trecho e retire dados privados. O Papeo usa o Ollama deste computador, sem baixar modelos, salvar o resultado ou enviar mensagens.",
      )}
    </p>
    <label class="field"
      >{t("Trecho a processar")}
      <textarea
        class="input"
        maxlength={MAX_INPUT}
        rows="5"
        disabled={busy || saving}
        bind:value={excerpt}
        oninput={clear}
      ></textarea>
    </label>
    <small>{excerpt.length.toLocaleString(locale())} / {MAX_INPUT.toLocaleString(locale())}</small>
    <label class="row consent"
      ><input
        type="checkbox"
        disabled={busy || saving}
        bind:checked={consent}
        onchange={() => {
          clear();
          models = [];
          chosen = "";
        }}
      />
      {t("Autorizo usar o Ollama local nesta janela. Confio na instalação deste computador.")}
    </label>
    <div class="row">
      <button
        class="btn"
        disabled={!consent || busy || saving}
        onclick={() => request({ kind: "list", consent })}>{t("Listar modelos locais")}</button
      >
      {#if models.length}
        <select
          class="input"
          aria-label={t("Modelo local")}
          disabled={busy || saving}
          bind:value={chosen}
          onchange={clear}
        >
          {#each models as m (m.digest + "|" + m.name)}<option value={m.name}>{m.name}</option>{/each}
        </select>
      {/if}
    </div>
    {#if model}
      <div class="row">
        <select
          class="input"
          aria-label={t("Tipo de ajuda")}
          disabled={busy || saving}
          bind:value={operation}
          onchange={clear}
        >
          {#each choices as pair}<option value={pair[0]}>{pair[1]}</option>{/each}
        </select>
        <select
          class="input"
          aria-label={t("Idioma do resultado")}
          disabled={busy || saving}
          bind:value={language}
          onchange={clear}
        >
          {#each Object.entries(languageNames) as [k, v]}<option value={k}>{v}</option>{/each}
        </select>
        <button
          class="btn btn-primary"
          disabled={!excerpt.trim() || !consent || busy || saving}
          onclick={generate}>{t("Processar trecho")}</button
        >
      </div>
    {/if}
    {#if busy}
      <div class="row" role="status">
        <LoaderCircle size={17} class="spin" />{t("Aguardando o Ollama…")}<button class="btn" onclick={cancel}
          >{t("Cancelar")}</button
        >
      </div>
    {/if}
    {#if output}
      <label class="field"
        >{t("Resultado para revisar")}
        <textarea
          class="input"
          rows="5"
          maxlength="8000"
          bind:this={resultArea}
          bind:value={output}
          oninput={() => {
            task = "";
            status = "";
          }}
        ></textarea>
      </label>
      {#if limited}<p class="warning">
          {t("O modelo atingiu o limite. O resultado pode estar incompleto.")}
        </p>{/if}
      <p>{t("O modelo pode errar. Confira nomes, datas e compromissos antes de usar o texto.")}</p>
      <div class="row">
        <button class="btn" onclick={copy}><Copy size={14} />{t("Copiar resultado")}</button>
        {#if insert && (operation === "reply" || operation === "translate")}
          <button
            class="btn btn-primary"
            disabled={!output.trim()}
            onclick={() => {
              if (!canUse() || !output.trim()) return;
              insert?.(output.trim());
              onclose();
            }}>{t("Usar como rascunho")}</button
          >
        {/if}
      </div>
      {#if operation === "tasks"}
        <p>
          {t("Escolha e edite uma tarefa por vez. O Organizador pode sincronizar as tarefas que você salvar.")}
        </p>
        <select
          class="input"
          aria-label={t("Tarefa sugerida")}
          disabled={saving}
          value={task}
          onchange={(e) => (task = e.currentTarget.value)}
        >
          <option value="">{t("Escolher tarefa")}</option>
          {#each tasks as item (item)}
            <option value={item} disabled={saved.includes(item)}>{item}</option>
          {/each}
        </select>
        <div class="row">
          <input
            class="input"
            maxlength="500"
            aria-label={t("Texto da tarefa")}
            disabled={saving}
            bind:value={task}
          />
          <button
            class="btn btn-primary"
            disabled={!task.trim() || saving || saved.includes(task.trim())}
            onclick={saveTask}><Check size={15} />{t("Criar tarefa")}</button
          >
        </div>
      {/if}
    {/if}
    {#if error}<p role="alert">{error}</p>{/if}
    {#if status}<p role="status">{status}</p>{/if}
  </div>
</Modal>

<style>
  .assistant {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 11px;
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  header,
  .row {
    display: flex;
    gap: 9px;
    align-items: center;
    flex-wrap: wrap;
  }
  h2,
  p {
    margin: 0;
  }
  h2 {
    font-size: 17px;
    flex: 1;
  }
  p,
  small {
    color: var(--text-muted);
    line-height: 1.5;
  }
  small {
    justify-self: end;
  }
  .field {
    display: grid;
    gap: 6px;
    font-weight: 500;
  }
  textarea.input {
    resize: vertical;
    height: auto;
    max-height: 42vh;
    width: 100%;
    line-height: 1.5;
    font-weight: 400;
  }
  .row .input {
    flex: 1 1 130px;
    min-width: 0;
    max-width: 100%;
  }
  .consent {
    flex-wrap: nowrap;
    align-items: baseline;
    cursor: pointer;
    line-height: 1.5;
  }
  .consent input {
    accent-color: var(--accent);
  }
  [role="alert"],
  .warning {
    color: var(--danger);
  }
</style>
