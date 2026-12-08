<script lang="ts">
  // Escolha de pessoas (spec 52, R54/R56): das conversas ou pelo número.
  // Os valores escolhidos são JIDs ou "+dígitos".
  import { Search, X, Plus } from "@lucide/svelte";
  import { t } from "../i18n.svelte";

  type Contact = { jid: string; name: string; phone?: string | null };

  let {
    contacts,
    selected = $bindable([]),
    max = 256,
  }: {
    contacts: Contact[];
    selected: string[];
    max?: number;
  } = $props();

  const MAX_ROWS = 200;

  let query = $state("");
  let number = $state("");
  let numberError = $state("");

  const fold = (s: string) =>
    s
      .normalize("NFD")
      .replace(/\p{M}/gu, "")
      .toLowerCase();
  const digitsOf = (s: string) => s.replace(/\D/g, "");

  const full = $derived(selected.length >= max);
  const filtered = $derived.by(() => {
    const q = fold(query.trim());
    const qd = digitsOf(query);
    if (!q) return contacts;
    return contacts.filter((c) => fold(c.name ?? "").includes(q) || (qd && digitsOf(c.phone ?? "").includes(qd)) || fold(c.phone ?? "").includes(q));
  });
  const shown = $derived(filtered.slice(0, MAX_ROWS));
  const hidden = $derived(Math.max(0, filtered.length - MAX_ROWS));

  function label(value: string) {
    if (value.startsWith("+")) return value;
    const c = contacts.find((x) => x.jid === value);
    return c?.name?.trim() || c?.phone || value.split("@")[0];
  }

  function toggle(jid: string) {
    if (selected.includes(jid)) selected = selected.filter((x) => x !== jid);
    else if (!full) selected = [...selected, jid];
  }

  function remove(value: string) {
    selected = selected.filter((x) => x !== value);
  }

  function addNumber() {
    const d = digitsOf(number);
    if (d.length < 8 || d.length > 15) {
      numberError = t("Número inválido: use o código do país e o DDD (ex.: +55 11 98765-4321).");
      return;
    }
    numberError = "";
    // Se o número já é de uma conversa, usa a própria conversa.
    const known = contacts.find((c) => c.phone && digitsOf(c.phone) === d);
    const value = known ? known.jid : `+${d}`;
    if (!selected.includes(value) && !full) selected = [...selected, value];
    number = "";
  }

  function enter(e: KeyboardEvent, action: () => void) {
    if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      action();
    }
  }
</script>

<div class="picker">
  {#if selected.length}
    <ul class="chips" aria-label={t("Escolhidos")}>
      {#each selected as value (value)}
        <li class="chip">
          <span class="chip-label">{label(value)}</span>
          <button type="button" class="chip-x" aria-label={t("Tirar {nome}", { nome: label(value) })} onclick={() => remove(value)}>
            <X size={12} />
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  <p class="count" class:limit={full}>{selected.length} / {max}</p>

  <div class="search">
    <Search size={14} />
    <input
      type="search"
      bind:value={query}
      placeholder={t("Buscar pessoas")}
      aria-label={t("Buscar pessoas")}
      autocomplete="off"
      onkeydown={(e) => enter(e, () => {})}
    />
  </div>

  <ul class="list">
    {#each shown as c (c.jid)}
      {@const on = selected.includes(c.jid)}
      <li>
        <label class="pick" class:off={!on && full}>
          <input type="checkbox" checked={on} disabled={!on && full} onchange={() => toggle(c.jid)} />
          <span class="who">
            <span class="ellip">{c.name?.trim() || c.phone || c.jid.split("@")[0]}</span>
            {#if c.name?.trim() && c.phone}<span class="sub">{c.phone}</span>{/if}
          </span>
        </label>
      </li>
    {:else}
      <li class="empty">{t("Nada encontrado.")}</li>
    {/each}
  </ul>
  {#if hidden}<p class="sub more">+{hidden}</p>{/if}

  <div class="by-number">
    <input
      type="tel"
      bind:value={number}
      placeholder="+55 11 98765-4321"
      aria-label={t("Adicionar pelo número")}
      autocomplete="off"
      aria-invalid={numberError ? "true" : undefined}
      oninput={() => (numberError = "")}
      onkeydown={(e) => enter(e, addNumber)}
    />
    <button type="button" class="btn small" disabled={full || !number.trim()} onclick={addNumber}>
      <Plus size={14} />{t("Adicionar pelo número")}
    </button>
  </div>
  {#if numberError}<p class="error" role="alert">{numberError}</p>{/if}
</div>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .chips {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    max-height: 84px;
    overflow-y: auto;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    max-width: 100%;
    padding: 2px 4px 2px 8px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--bg-hover);
    font-size: 12px;
  }
  .chip-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 200px;
  }
  .chip-x {
    display: inline-grid;
    place-items: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--text-muted);
  }
  .chip-x:hover,
  .chip-x:focus-visible {
    background: var(--border);
    color: var(--text);
  }
  .count {
    margin: 0;
    font-size: 12px;
    color: var(--text-muted);
  }
  .count.limit {
    color: var(--danger);
  }
  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text-muted);
  }
  .search input {
    flex: 1;
    min-width: 0;
    height: 34px;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
    font: inherit;
  }
  .search:focus-within,
  .by-number input:focus {
    border-color: var(--primary);
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: min(240px, 36vh);
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 8px;
  }
  .pick {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    cursor: pointer;
    font-size: 13px;
    min-width: 0;
  }
  .pick:hover {
    background: var(--bg-hover);
  }
  .pick.off {
    opacity: 0.5;
    cursor: default;
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .ellip {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub,
  .empty {
    font-size: 12px;
    color: var(--text-muted);
  }
  .empty {
    padding: 10px;
    text-align: center;
  }
  .more {
    margin: 0;
  }
  .by-number {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .by-number input {
    flex: 1;
    min-width: 0;
    height: 34px;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    outline: none;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .by-number input[aria-invalid="true"] {
    border-color: var(--danger);
  }
  .btn.small {
    height: 34px;
    padding: 0 10px;
    font-size: 12px;
    flex-shrink: 0;
    gap: 4px;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .error {
    margin: 0;
    font-size: 12px;
    color: var(--danger);
  }
  @media (max-width: 460px) {
    .by-number {
      flex-direction: column;
      align-items: stretch;
    }
  }
</style>
