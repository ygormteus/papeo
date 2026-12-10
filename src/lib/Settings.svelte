<script module lang="ts">
  /** Última aba aberta: volta nela ao reabrir as configurações (só nesta sessão). */
  let lastTab = "geral";
</script>

<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { t } from "./i18n.svelte";
  import { TAB_LABEL, type SettingsTab, type SettingsTarget } from "./settingsIndex";
  import SyncSettings from "./SyncSettings.svelte";
  import { BellOff, Cloud, FolderOpen, Info, Monitor, ShieldCheck, SlidersHorizontal } from "@lucide/svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import PinDialog from "./PinDialog.svelte";
  import QuickReplies from "./QuickReplies.svelte";
  import AppearanceSection from "./settings/AppearanceSection.svelte";
  import ModeSection from "./settings/ModeSection.svelte";
  import VoiceSection from "./settings/VoiceSection.svelte";
  import SpeechSection from "./settings/SpeechSection.svelte";
  import MailSection from "./settings/MailSection.svelte";
  import NotificationsSection from "./settings/NotificationsSection.svelte";
  import PrivacySection from "./settings/PrivacySection.svelte";
  import SystemSection from "./settings/SystemSection.svelte";
  import DiagnosticsSection from "./settings/DiagnosticsSection.svelte";
  import UpdatesSection from "./settings/UpdatesSection.svelte";
  import FilesSection from "./settings/FilesSection.svelte";
  import BackupSection from "./settings/BackupSection.svelte";
  import AboutSection from "./settings/AboutSection.svelte";
  import { api, errorMessage, type Snapshot } from "./api";

  let {
    snap,
    run,
    onrestore,
    onnotes,
    target = null,
  }: {
    snap: Snapshot;
    run: (action: Promise<Snapshot | void>) => Promise<unknown>;
    onrestore: (path: string, preview: { services: string[]; tasks?: number | null; notes?: number | null }) => void;
    onnotes: (mode: "available" | "installed") => void;
    /** Opção a mostrar ao abrir (vinda da busca): troca de aba, rola e destaca a linha. */
    target?: SettingsTarget | null;
  } = $props();


  const settings = $derived(snap.settings);
  let backupMessage = $state("");
  let privacyMessage = $state("");
  let pinDialog = $state<"create" | "change" | "remove" | null>(null);
  let orphans = $state<number | null>(null);
  let confirmOrphans = $state(false);

  const refreshOrphans = () =>
    api
      .getOrphanSessions()
      .then((n) => (orphans = n))
      .catch(() => (orphans = null));

  onMount(refreshOrphans);

  async function setLock(enabled: boolean, afterMinutes = settings.lock.afterMinutes) {
    privacyMessage = "";
    try {
      await run(api.setLock(enabled, afterMinutes));
    } catch (err) {
      privacyMessage = errorMessage(err);
    }
  }

  async function cleanOrphans() {
    confirmOrphans = false;
    privacyMessage = "";
    try {
      const n = await api.cleanOrphanSessions();
      privacyMessage = n === 1 ? t("1 sessão antiga será apagada.") : t("{n} sessões antigas serão apagadas.", { n });
      orphans = 0;
      setTimeout(refreshOrphans, 4000);
    } catch (err) {
      privacyMessage = errorMessage(err);
    }
  }

  const TAB_ICON = {
    geral: SlidersHorizontal,
    notificacoes: BellOff,
    privacidade: ShieldCheck,
    sistema: Monitor,
    arquivos: FolderOpen,
    dados: Cloud,
    sobre: Info,
  };
  const TABS = (Object.keys(TAB_LABEL) as SettingsTab[]).map((id) => ({
    id,
    label: TAB_LABEL[id], // traduzido na exibição
    icon: TAB_ICON[id],
  }));
  type Tab = SettingsTab;

  // Com atualização pendente, abre direto onde está o botão de atualizar.
  let tab = $state<Tab>(
    untrack(() => target?.tab ?? (snap.update.state === "available" ? "sistema" : (lastTab as Tab))),
  );

  // Busca (⌘K): vai à aba, rola até a linha, destaca e põe o foco no controle dela.
  $effect(() => {
    const tg = target;
    if (!tg) return;
    untrack(() => selectTab(tg.tab));
    // Algumas seções (Sincronização) só aparecem depois de carregar o status:
    // tenta por até ~1 s antes de desistir (fica só na aba).
    let tries = 0;
    const find = () => {
      const heads = [...(page?.querySelectorAll<HTMLElement>(".row .label, h2") ?? [])];
      const hit = heads.find((el) => el.textContent?.trim() === t(tg.label));
      const row = hit?.closest<HTMLElement>(".row, section");
      if (!row) {
        if (++tries < 60 && target === tg) requestAnimationFrame(find);
        return;
      }
      row.scrollIntoView({ block: "center" });
      row.classList.remove("found");
      void row.offsetWidth; // reinicia a animação se a mesma linha for buscada de novo
      row.classList.add("found");
      // Num grupo de opções, o foco vai na opção marcada.
      (row.querySelector<HTMLElement>("[role=radio][aria-checked=true], input[type=radio]:checked") ?? row
        .querySelector<HTMLElement>(
          ":is(button, input, select, textarea, [role=switch]):not(:disabled, [aria-disabled=true])",
        ))
        ?.focus({ preventScroll: true });
    };
    tick().then(find);
  });
  let page = $state<HTMLDivElement>();

  function selectTab(id: Tab) {
    tab = id;
    lastTab = id;
    if (page) page.scrollTop = 0;
  }

  /** Setas, Home e End entre as abas (padrão WAI-ARIA de abas com ativação automática). */
  function tabKey(e: KeyboardEvent) {
    const i = TABS.findIndex((x) => x.id === tab);
    const next =
      e.key === "ArrowRight" ? (i + 1) % TABS.length
      : e.key === "ArrowLeft" ? (i - 1 + TABS.length) % TABS.length
      : e.key === "Home" ? 0
      : e.key === "End" ? TABS.length - 1
      : -1;
    if (next === -1) return;
    e.preventDefault();
    selectTab(TABS[next].id);
    document.getElementById(`tab-${TABS[next].id}`)?.focus();
  }
</script>

<div class="page" bind:this={page}>
  <header class="head">
    <h1>{t("Configurações")}</h1>
    <div class="tabs" role="tablist" aria-label={t("Seções das configurações")}>
      {#each TABS as tb (tb.id)}
        {@const Icon = tb.icon}
        <button
          id="tab-{tb.id}"
          class="tab"
          role="tab"
          aria-selected={tab === tb.id}
          aria-controls={tab === tb.id ? `panel-${tb.id}` : undefined}
          tabindex={tab === tb.id ? 0 : -1}
          onclick={() => selectTab(tb.id)}
          onkeydown={tabKey}
        >
          <Icon size={15} />
          {t(tb.label)}
          {#if tb.id === "sistema" && snap.update.state === "available"}
            <span class="tab-dot" aria-label={t("Atualização disponível")}></span>
          {/if}
        </button>
      {/each}
    </div>
  </header>

  <div class="panel" id="panel-{tab}" role="tabpanel" aria-labelledby="tab-{tab}">
    {#if tab === "geral"}
      <AppearanceSection {snap} {run} />
      <ModeSection {snap} {run} />
      <QuickReplies replies={settings.quickReplies} {run} />
      <VoiceSection {snap} {run} />
      <SpeechSection />
      <MailSection {snap} {run} />
    {:else if tab === "notificacoes"}
      <NotificationsSection {snap} {run} />
    {:else if tab === "privacidade"}
      <PrivacySection
        {snap}
        {run}
        {orphans}
        message={privacyMessage}
        {setLock}
        onpin={(mode) => (pinDialog = mode)}
        onconfirmorphans={() => (confirmOrphans = true)}
      />
    {:else if tab === "sistema"}
      <SystemSection {snap} {run} />
      <DiagnosticsSection {snap} {run} />
      <UpdatesSection {snap} {run} {onnotes} />
    {:else if tab === "arquivos"}
      <FilesSection {snap} {run} onerror={(m) => (backupMessage = m)} />
    {:else if tab === "dados"}
      <SyncSettings />
      <BackupSection message={backupMessage} onmessage={(m) => (backupMessage = m)} {onrestore} />
    {:else if tab === "sobre"}
      <AboutSection {snap} {run} />
    {/if}
  </div>
</div>

{#if pinDialog}
  <PinDialog
    mode={pinDialog}
    onclose={() => (pinDialog = null)}
    ondone={(next) => {
      pinDialog = null;
      run(Promise.resolve(next));
    }}
  />
{/if}

{#if confirmOrphans}
  <ConfirmDialog
    title={orphans === 1 ? t("Apagar 1 sessão antiga?") : t("Apagar {n} sessões antigas?", { n: orphans ?? 0 })}
    message={t("Os logins e conversas guardadas dessas contas serão apagados deste computador e não podem ser recuperados. Se você restaurar depois um backup que as use, cada serviço pedirá login de novo.")}
    confirmLabel={t("Apagar")}
    onclose={() => (confirmOrphans = false)}
    onconfirm={cleanOrphans}
  />
{/if}

<style>
  .page {
    height: 100%;
    overflow-y: auto;
    padding: 0 32px 40px;
  }

  /* Título e abas ficam à vista enquanto o conteúdo rola. */
  .head {
    position: sticky;
    top: 0;
    z-index: 1;
    padding: 30px 0 0;
    /* Mesmo fundo da janela (`app.css`). */
    background: var(--bg-sidebar);
    border-bottom: 1px solid var(--border);
  }

  .tabs {
    display: flex;
    gap: 4px;
    overflow-x: auto;
    scrollbar-width: none;
  }

  /* Área estreita (janela mínima com a barra lateral aberta): as abas perdem
     o ícone para todas caberem sem rolar. */
  .head {
    container-type: inline-size;
  }

  @container (max-width: 760px) {
    .tab :global(svg) {
      display: none;
    }
  }

  .tab {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 40px;
    padding: 0 12px;
    border: 0;
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
    background: none;
    color: var(--text-muted);
    font-size: 14px;
    white-space: nowrap;
  }

  .tab:hover {
    color: var(--text);
  }

  .tab[aria-selected="true"] {
    color: var(--text);
    font-weight: 550;
    border-bottom-color: var(--text);
  }

  .tab:focus-visible {
    outline-offset: -2px;
    border-radius: 6px 6px 0 0;
  }

  .tab-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent);
  }

  /* Linha encontrada pela busca: um realce que some sozinho. */
  .page :global(.found) {
    border-radius: 10px;
    animation: found 2.2s ease-out;
  }

  @keyframes found {
    0%,
    40% {
      background: color-mix(in srgb, var(--accent) 16%, transparent);
      box-shadow: 0 0 0 8px color-mix(in srgb, var(--accent) 16%, transparent);
    }
    100% {
      background: transparent;
      box-shadow: 0 0 0 8px transparent;
    }
  }

  .panel {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding-top: 20px;
  }

  h1 {
    margin: 0 0 14px;
    font-size: 30px;
    font-weight: 500;
    letter-spacing: -0.02em;
  }

  /* Estilos comuns às seções (`settings/*.svelte`): só nas que levam `sset`,
     para não vazar para SyncSettings, QuickReplies e UsageList. */
  :global(.card.sset) {
    padding: 18px 22px 6px;
  }

  :global(.sset > h2) {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 0 6px;
    font-size: 16px;
    font-weight: 600;
  }

  :global(.sset > h2 svg) {
    color: var(--text-muted);
  }

  :global(.sset .row) {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    padding: 14px 0;
    border-top: 1px solid var(--border);
  }

  :global(.sset > h2 + .row) {
    border-top: 0;
  }

  :global(.sset .text) {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  :global(.sset .label) {
    font-weight: 500;
  }

  :global(.sset .hint) {
    font-size: 13px;
    color: var(--text-muted);
  }

  :global(.sset .choices) {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
  }

  :global(.sset .choices .btn) {
    height: 34px;
  }

  :global(.sset .choices > .time) {
    height: 34px;
    width: 124px;
  }

  :global(.sset .select) {
    height: 34px;
    width: auto;
  }

  :global(.sset .row.stack) {
    flex-direction: column;
    align-items: stretch;
    gap: 12px;
  }

  :global(.sset .row > .segmented) {
    display: inline-flex;
    flex: none;
    padding: 3px;
    gap: 2px;
    border-radius: 10px;
    background: var(--bg-hover);
  }

  :global(.sset .row > .segmented button) {
    height: 28px;
    padding: 0 12px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text-muted);
    font-size: 13.5px;
  }

  :global(.sset .row > .segmented button.selected) {
    background: var(--bg);
    color: var(--text);
    box-shadow: 0 1px 2px rgb(0 0 0 / 0.08);
  }

  :global(.sset .muted) {
    color: var(--text-muted);
  }

  :global(.sset .message) {
    margin: 0 0 14px;
    color: var(--text-muted);
  }
</style>
