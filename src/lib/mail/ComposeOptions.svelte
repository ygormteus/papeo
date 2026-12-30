<script lang="ts" module>
  /** Prazos do lembrete sem resposta, em dias (spec 65, R1). */
  export const REMIND_DAYS = [1, 2, 3, 5, 7, 14];
</script>

<script lang="ts">
  // "Mais opções" do editor de e-mail (spec 64, R9–R11): o que é de uso raro
  // sai do rodapé. O que está ligado aparece acima dele, no `MailComposer`.
  import { tick } from "svelte";
  import { BellRing, CalendarClock, ChevronDown, Cloud, MailCheck, PackageCheck } from "@lucide/svelte";
  import { t } from "../i18n.svelte";

  let {
    receipt = $bindable(false),
    delivery = $bindable(false),
    remind = $bindable(null),
    disabled = false,
    onschedule,
    canSchedule = true,
    oncloud,
  }: {
    receipt?: boolean;
    delivery?: boolean;
    /** Dias até lembrar; `null` = não lembrar. */
    remind?: number | null;
    disabled?: boolean;
    /** Sem ele, "Agendar envio" não aparece. */
    onschedule?: () => void;
    canSchedule?: boolean;
    /** Só com conta do Nextcloud conectada. */
    oncloud?: () => void;
  } = $props();

  let open = $state(false);
  let button: HTMLButtonElement | undefined = $state();
  let panel: HTMLDivElement | undefined = $state();
  const id = $props.id();

  export function focus() {
    button?.focus();
  }

  function toggle() {
    open = !open;
    // O Safari não põe o foco no botão clicado: sem isto, o Esc iria para o
    // editor e o fecharia.
    if (open) void tick().then(() => panel?.querySelector<HTMLElement>("button:not(:disabled), input, select")?.focus());
  }

  $effect(() => {
    if (disabled) open = false;
  });
  $effect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      const at = e.target as Node;
      if (!panel?.contains(at) && !button?.contains(at)) open = false;
    };
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  });

  function keydown(e: KeyboardEvent) {
    // Enter numa caixa ou lista enviaria o formulário, ou seja, o e-mail.
    if (e.key === "Enter" && !e.ctrlKey && !e.metaKey && open) {
      const at = e.target;
      if (at instanceof HTMLInputElement || at instanceof HTMLSelectElement) {
        e.preventDefault();
        if (at instanceof HTMLInputElement) at.click();
        return;
      }
    }
    if (e.key !== "Escape" || !open) return;
    e.preventDefault();
    e.stopPropagation();
    open = false;
    focus();
  }
  function left(e: FocusEvent) {
    const next = e.relatedTarget as Node | null;
    if (next && !panel?.contains(next) && next !== button) open = false;
  }
  function pick(run?: () => void) {
    open = false;
    focus();
    run?.();
  }
</script>

<button
  type="button"
  class="btn"
  bind:this={button}
  onclick={toggle}
  onkeydown={keydown}
  {disabled}
  aria-expanded={open}
  aria-controls={open ? id : undefined}
>
  {t("Mais opções")} <ChevronDown size={15} />
</button>
{#if open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div {id} class="options" role="group" aria-label={t("Mais opções")} bind:this={panel} onkeydown={keydown} onfocusout={left}>
    {#if onschedule}
      <button type="button" class="row" disabled={!canSchedule} onclick={() => pick(onschedule)}>
        <CalendarClock size={16} /> <span>{t("Agendar envio")}</span>
      </button>
    {/if}
    {#if oncloud}
      <button type="button" class="row" onclick={() => pick(oncloud)}>
        <Cloud size={16} /> <span>{t("Do Nextcloud")}</span>
      </button>
    {/if}
    <label class="row">
      <BellRing size={16} />
      <span>{t("Lembrar se ninguém responder")}</span>
      <select bind:value={remind}>
        <option value={null}>{t("Não lembrar")}</option>
        {#each REMIND_DAYS as n (n)}
          <option value={n}>{n === 1 ? t("Em 1 dia") : t("Em {n} dias", { n })}</option>
        {/each}
      </select>
    </label>
    <label class="row" title={t("Pedir confirmação de leitura: quem receber decide se confirma que abriu o e-mail.")}>
      <MailCheck size={16} />
      <span>{t("Confirmação de leitura")}</span>
      <input type="checkbox" bind:checked={receipt} />
    </label>
    <label
      class="row"
      title={t("Pedir confirmação de entrega: o servidor avisa quando o e-mail chega à caixa de quem recebe. Depende dos servidores e pode nunca chegar.")}
    >
      <PackageCheck size={16} />
      <span>{t("Confirmação de entrega")}</span>
      <input type="checkbox" bind:checked={delivery} />
    </label>
  </div>
{/if}

<style>
  /* Ancorado no rodapé (`position: relative`), para não sair pela borda num
     painel estreito. */
  .options {
    position: absolute;
    bottom: calc(100% - 4px);
    left: 16px;
    z-index: 20;
    width: 360px;
    max-width: calc(100% - 32px);
    padding: 5px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--bg);
    box-shadow: var(--shadow-pop);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 36px;
    padding: 2px 10px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 13px;
    text-align: left;
  }
  .row:hover:not(:disabled),
  button.row:focus-visible {
    background: var(--bg-hover);
  }
  .row:disabled {
    opacity: 0.5;
  }
  .row :global(svg) {
    flex-shrink: 0;
    color: var(--text-muted);
  }
  .row span {
    flex: 1;
    min-width: 0;
  }
  .row input {
    flex-shrink: 0;
    width: 16px;
    height: 16px;
    accent-color: var(--primary);
  }
  .row select {
    flex-shrink: 0;
    height: 28px;
    padding: 0 6px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
  }
</style>
