<script lang="ts">
  import { Trash2 } from "@lucide/svelte";
  import type { ServiceView } from "../api";
  import { t } from "../i18n.svelte";
  import { createItem, items, type Item, type TagRule } from "./records";
  import { matchesRule, type MailHit } from "./mail";
  import type { Change } from "./hub";
  let {
    service,
    rows,
    listed,
    busy,
    change,
  }: {
    service: ServiceView;
    rows: Item[];
    listed: MailHit[];
    busy: boolean;
    change: Change;
  } = $props();
  let field = $state<TagRule["field"]>("sender");
  let pattern = $state("");
  let label = $state("");
  const rules = $derived(items(rows, "rule"));
  const rule = $derived<TagRule>({ kind: "rule", field, pattern: pattern.trim(), label: label.trim() });
  const matches = $derived(listed.filter((h) => matchesRule(h.message, rule)));
  const valid = $derived(
    !!rule.label &&
      !!rule.pattern &&
      !rules.some(
        (r) => r.data.field === field && r.data.pattern === rule.pattern && r.data.label === rule.label,
      ),
  );
  const fields = $derived({
    sender: t("Endereço do remetente"),
    domain: t("Domínio exato"),
    subject: t("Assunto contém"),
  });
  async function save() {
    if (valid && (await change(service, createItem(rule)))) pattern = label = "";
  }
</script>

<details class="box">
  <summary>{t("Regras de etiquetas")} · {rules.length}</summary>
  <div class="stack">
    <small>{t("A classificação é local e automática. Nenhuma regra move, exclui ou responde e-mails.")}</small>
    {#each rules as row (row.key)}
      <div class="line">
        <span class="grow">{fields[row.data.field]} · {row.data.pattern}</span>
        <span class="flag">{row.data.label}</span>
        <button
          class="icon-btn"
          aria-label={t("Remover regra")}
          disabled={busy}
          onclick={() => change(service, row, true)}><Trash2 size={15} /></button
        >
      </div>
    {/each}
    <form
      class="stack"
      onsubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <div class="fields">
        <label class="field"
          >{t("Condição")}<select class="input" bind:value={field}>
            {#each Object.entries(fields) as [key, value]}<option value={key}>{value}</option>{/each}
          </select></label
        >
        <label class="field"
          >{t("Procurar por")}<input
            class="input"
            type={field === "sender" ? "email" : "text"}
            required
            maxlength="150"
            bind:value={pattern}
          /></label
        >
        <label class="field"
          >{t("Aplicar etiqueta")}<input class="input" required maxlength="24" bind:value={label} /></label
        >
      </div>
      {#if pattern.trim()}
        <div class="stack" aria-live="polite">
          <small>{t("Prévia nas listas carregadas desta conta")}: {matches.length}</small>
          {#each matches.slice(0, 3) as h (h.key)}<span class="cut"
              >{h.message.subject || t("(sem assunto)")}</span
            >{/each}
        </div>
      {/if}
      <button class="btn" disabled={busy || !valid}>{t("Criar regra")}</button>
    </form>
  </div>
</details>
