<script lang="ts">
  import { t } from "./i18n.svelte";
  import {
    Inbox,
    MessagesSquare,
    AppWindow,
    Circle,
    Columns2,
    Globe,
    Activity,
    Lock,
    LockOpen,
    Mail,
    MessageCircle,
    Minus,
    Monitor,
    NotebookPen,
    Moon,
    PanelLeft,
    Plus,
    RotateCw,
    Rows2,
    Search,
    Snowflake,
    Sun,
  } from "@lucide/svelte";
  import type { Snippet } from "svelte";
  import ServiceAvatar from "./ServiceAvatar.svelte";
  import {
    MODE_LABEL,
    THEME_OPTIONS,
    isInsecure,
    hasBrokenProbe,
    modKey,
    serviceColor,
    type Appearance,
    type ServiceView,
  } from "./api";

  let {
    active,
    appearance,
    ontogglesidebar,
    onsearch,
    onhub,
    dueCount=0,
    onsocial,
    ontheme,
    onreload,
    onhibernate,
    onsite,
    onzoom,
    panelOpen,
    onpanel,
    lockable,
    onlock,
    extra,
    twin = false,
    diagnostics = false,
    ondiagnostics,
    onunsplit,
    onsplit,
    splitDir,
    onsplitdir,
    splitCollapsed = false,
    splitMemory,
    ondetach,
  }: {
    active: ServiceView | null;
    appearance: Appearance;
    ontogglesidebar: () => void;
    onsearch: () => void;
    onhub?: () => void;
    dueCount?:number;
    onsocial?: () => void;
    ontheme: () => void;
    onreload: () => void;
    onhibernate: () => void;
    /** Conta com o leitor de e-mail: mostra o site (`true`) ou volta ao leitor. */
    onsite: (site: boolean) => void;
    /** Zoom absoluto (`zoom`) ou relativo (`delta`). */
    onzoom: (change: { zoom?: number; delta?: number }) => void;
    /** Painel de tarefas e anotações do contato. */
    panelOpen: boolean;
    onpanel: () => void;
    lockable: boolean;
    onlock: () => void;
    /** Conteúdo ao lado da busca (o resumo, no Início). */
    extra?: Snippet;
    /** Há outra conta do mesmo serviço: destaca a troca de conta. */
    twin?: boolean;
    /** Modo de diagnóstico ligado: avisa quando o site da conta mudou. */
    diagnostics?: boolean;
    ondiagnostics?: () => void;
    /** Tela dividida aberta: "Fechar divisão" (fica a conta em foco). */
    onunsplit?: () => void;
    /** Conta aberta sem divisão: "Dividir tela" (escolher a outra conta). */
    onsplit?: (x: number, y: number) => void;
    /** Divisão em 2: orientação atual, para "Trocar para…" (spec 44, R4). */
    splitDir?: "columns" | "rows";
    onsplitdir?: () => void;
    /** Divisão recolhida por falta de espaço (spec 44, R12). */
    splitCollapsed?: boolean;
    /** Memória somada dos painéis (spec 44, R15), na dica de "Fechar divisão". */
    splitMemory?: string;
    /** Abrir a conta aberta numa janela separada (spec 32). */
    ondetach?: () => void;
  } = $props();

  const ZOOM_MIN = 0.5;
  const ZOOM_MAX = 2;
  const THEME_ICON = { system: Monitor, light: Sun, dark: Moon, oled: Circle };
  const ThemeIcon = $derived(THEME_ICON[appearance]);
  const themeLabel = $derived(t(THEME_OPTIONS.find((o) => o.value === appearance)?.label ?? ""));
  const nextLabel = $derived(
    t(THEME_OPTIONS[(THEME_OPTIONS.findIndex((o) => o.value === appearance) + 1) % THEME_OPTIONS.length].label),
  );
</script>

<header class="topbar" data-tauri-drag-region>
  <button class="icon-btn ghost" onclick={ontogglesidebar} aria-label={t("Recolher ou expandir a barra lateral")}>
    <PanelLeft size={18} />
  </button>
  <span class="divider" aria-hidden="true"></span>
  <button class="search" onclick={onsearch} aria-label={t("Buscar contas, contatos e configurações")} title={t("Buscar ({atalho}K)", { atalho: modKey })}>
    <Search size={17} />
    <span>{t("Buscar")}</span>
    <kbd>{modKey} K</kbd>
  </button>

  {#if onhub}
    <button class="icon-btn central" onclick={onhub} aria-label={t("Central de comunicação")}
      aria-describedby={dueCount?"central-deadlines":undefined}
      title={dueCount?t("Pendências no prazo ou atrasadas: {n}",{n:dueCount}):t("Central de comunicação")}>
      <Inbox size={18} />
      {#if dueCount}<span class="due" aria-hidden="true">{dueCount>99?"99+":dueCount}</span>{/if}
    </button>
    {#if dueCount}<span id="central-deadlines" hidden>{t("Pendências no prazo ou atrasadas: {n}",{n:dueCount})}</span>{/if}
  {/if}
  {#if onsocial}
    <button class="icon-btn" onclick={onsocial} aria-label={t("Mensagens da conta")} title={t("Mensagens da conta")}>
      <MessagesSquare size={17} />
    </button>
  {/if}

  {#if extra}
    <span class="divider" aria-hidden="true"></span>
    {@render extra()}
  {/if}

  {#if active}
    {#key active.id}
      <span
        class="current"
        class:flash={twin || !!active.context}
        style:--acc={serviceColor(active)}
        data-tauri-drag-region
      >
        <ServiceAvatar service={active} size={20} />
        <span class="name" data-tauri-drag-region>{active.name}</span>
        {#if active.context && t(MODE_LABEL[active.context]).toLowerCase() !== active.name.trim().toLowerCase()}
          <span class="ctx" data-tauri-drag-region>{t(MODE_LABEL[active.context])}</span>
        {/if}
      </span>
    {/key}
  {/if}

  {#if active && isInsecure(active)}
    <span
      class="alert"
      role="status"
      title={t("Este site usa http: o que você envia e recebe pode ser lido por quem estiver na mesma rede.")}
    >
      <LockOpen size={15} /> <span class="alert-text">{t("Conexão não criptografada")}</span>
    </span>
  {/if}

  {#if active?.status === "unresponsive" || active?.status === "loggedOut"}
    {@const message =
      active.status === "unresponsive"
        ? t("{nome} não responde — recarregue a conta.", { nome: active.name })
        : t("{nome} está desconectado — faça login de novo.", { nome: active.name })}
    <span class="alert" class:danger={active.status === "unresponsive"} role="status" title={message}>
      <span class="alert-text">{message}</span>
    </span>
  {/if}

  {#if diagnostics && active && hasBrokenProbe(active)}
    <button
      class="alert alert-btn"
      onclick={ondiagnostics}
      title={t("O Papeo não encontra mais parte do site desta conta; algum recurso pode não funcionar. Clique para ver o diagnóstico.")}
    >
      <Activity size={15} /> <span class="alert-text">{t("O site mudou")}</span>
    </button>
  {/if}

  <div class="spacer" data-tauri-drag-region></div>

  {#if active?.mail || active?.kind === "nextcloud" || active?.kind === "whatsapp"}
    <!-- E-mail por IMAP, Talk pela API ou WhatsApp pela conexão nativa:
         leitor do Papeo ou o site. -->
    <button
      class="btn view-toggle"
      onclick={() => onsite(!!active.reader)}
      title={active.reader
        ? active.kind === "nextcloud"
          ? t("Abrir o site do Nextcloud (carrega a página)")
          : active.kind === "whatsapp"
            ? t("Abrir o site do WhatsApp (carrega a página)")
            : t("Abrir o site do e-mail (carrega a página)")
        : active.kind === "nextcloud" && (!active.talk || active.talk.site)
          ? t("Usar o leitor do Papeo para o Talk (libera a memória do site)")
          : active.kind === "whatsapp" && !active.whatsappReader
            ? t("Usar o leitor do Papeo para o WhatsApp (experimental; libera a memória do site)")
            : t("Voltar ao leitor do Papeo (libera a memória do site)")}
    >
      {#if active.reader}<Globe size={15} />
        {t("Abrir no site")}{:else if active.kind === "nextcloud"}<MessageCircle size={15} />
        {active.talk && !active.talk.site ? t("Voltar ao leitor") : t("Abrir no leitor")}{:else if active.kind === "whatsapp"}<MessageCircle size={15} />
        {active.whatsappReader ? t("Voltar ao leitor") : t("Abrir no leitor")}{:else}<Mail size={15} /> {t("Voltar ao leitor")}{/if}
    </button>
  {/if}
  {#if active}
    <!-- No leitor do Papeo (e-mail, Talk), o zoom vale para a tela dele. -->
    <div class="zoom" role="group" aria-label={t("Zoom de {nome}", { nome: active.name })}>
      <button
        onclick={() => onzoom({ delta: -0.1 })}
        disabled={active.zoom <= ZOOM_MIN + 0.001}
        title={t("Diminuir ({atalho}−)", { atalho: modKey })}
        aria-label={t("Diminuir o zoom")}
      >
        <Minus size={15} />
      </button>
      <button
        class="level"
        class:changed={Math.abs(active.zoom - 1) > 0.001}
        onclick={() => onzoom({ zoom: 1 })}
        title={t("Voltar ao tamanho real ({atalho}⇧0)", { atalho: modKey })}
        aria-label={t("Zoom em {n}%. Voltar ao tamanho real", { n: Math.round(active.zoom * 100) })}
      >
        {Math.round(active.zoom * 100)}%
      </button>
      <button
        onclick={() => onzoom({ delta: 0.1 })}
        disabled={active.zoom >= ZOOM_MAX - 0.001}
        title={t("Aumentar ({atalho}+)", { atalho: modKey })}
        aria-label={t("Aumentar o zoom")}
      >
        <Plus size={15} />
      </button>
    </div>
  {/if}
  {#if active && !active.reader}
    <button
      class="icon-btn"
      class:pressed={panelOpen}
      onclick={onpanel}
      title={t("Tarefas e anotações ({atalho}⇧N)", { atalho: modKey })}
      aria-label={t("Tarefas e anotações")}
      aria-pressed={panelOpen}
    >
      <NotebookPen size={17} />
    </button>
    <!-- Conta travada: o próprio botão de recarregar vira o destaque (sem um segundo "Recarregar" no alerta). -->
    <button
      class="icon-btn"
      class:urgent={active.status === "unresponsive"}
      onclick={onreload}
      title={t("Recarregar ({atalho}R)", { atalho: modKey })}
      aria-label={t("Recarregar {nome}", { nome: active.name })}
    >
      <RotateCw size={17} />
    </button>
    <button class="icon-btn" onclick={onhibernate} title={t("Hibernar e liberar memória")} aria-label={t("Hibernar {nome}", { nome: active.name })}>
      <Snowflake size={17} />
    </button>
  {/if}
  {#if onsplit}
    <button
      class="icon-btn"
      onclick={(e) => {
        const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
        onsplit(r.left, r.bottom + 4);
      }}
      title={t("Dividir a tela (ou arraste uma conta da barra lateral para cá)")}
      aria-label={t("Dividir a tela")}
    >
      <Columns2 size={17} />
    </button>
  {/if}
  {#if ondetach}
    <button class="icon-btn" onclick={ondetach} title={t("Abrir em janela separada")} aria-label={t("Abrir em janela separada")}>
      <AppWindow size={17} />
    </button>
  {/if}
  {#if splitCollapsed}
    <span class="alert" role="status" title={t("Divisão recolhida: janela pequena")}>
      <span class="alert-text">{t("Divisão recolhida: janela pequena")}</span>
    </span>
  {/if}
  {#if splitDir && onsplitdir}
    {@const label = splitDir === "columns" ? t("Trocar para um sobre o outro") : t("Trocar para lado a lado")}
    <button class="icon-btn" onclick={onsplitdir} title={label} aria-label={label}>
      {#if splitDir === "columns"}<Rows2 size={17} />{:else}<Columns2 size={17} />{/if}
    </button>
  {/if}
  {#if onunsplit}
    {@const closeLabel = t("Fechar divisão (fica {nome})", { nome: active?.name ?? "" })}
    <button
      class="icon-btn on"
      onclick={onunsplit}
      title={splitMemory ? `${closeLabel} · ${splitMemory}` : closeLabel}
      aria-label={splitMemory ? `${t("Fechar divisão")} · ${splitMemory}` : t("Fechar divisão")}
    >
      <Columns2 size={17} />
    </button>
  {/if}
  {#if lockable}
    <button class="icon-btn" onclick={onlock} title={t("Bloquear agora ({atalho}L)", { atalho: modKey })} aria-label={t("Bloquear o Papeo")}>
      <Lock size={17} />
    </button>
  {/if}
  <button
    class="icon-btn ghost"
    onclick={ontheme}
    title={t("Tema: {atual} (clique para {proximo})", { atual: themeLabel, proximo: nextLabel })}
    aria-label={t("Tema: {atual}. Mudar para {proximo}", { atual: themeLabel, proximo: nextLabel })}
  >
    <ThemeIcon size={17} fill={appearance === "oled" ? "currentColor" : "none"} />
  </button>
</header>

<style>
  .central {position:relative}
  .due {position:absolute;inset:-5px -6px auto auto;min-width:16px;line-height:16px;padding:0 4px;font-size:10px;font-weight:700;color:var(--bg);background:var(--text);border-radius:10px}
  .topbar {
    display: flex;
    /* Barras compridas continuam navegáveis com zoom e em janelas pequenas. */
    overflow-x: auto;
    scrollbar-width: thin;
    align-items: center;
    gap: 8px;
    height: var(--topbar-h);
    padding: 0 16px 0 20px;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
    flex: none;
  }

  .divider {
    width: 1px;
    height: 20px;
    margin: 0 6px;
    background: var(--border);
  }

  .search {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    padding: 0 8px 0 10px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    font-size: 15px;
  }

  .search:hover {
    background: var(--bg-hover);
  }

  kbd {
    font-family: inherit;
    font-size: 11.5px;
    padding: 1px 6px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--text-muted);
  }

  .current {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    margin-left: 12px;
    padding-left: 16px;
    border-left: 1px solid var(--border);
    font-weight: 550;
  }

  .ctx {
    padding: 1px 7px;
    border-radius: 999px;
    border: 1px solid color-mix(in srgb, var(--acc) 55%, transparent);
    background: color-mix(in srgb, var(--acc) 12%, transparent);
    font-size: 11.5px;
    font-weight: 550;
  }

  /* Ao trocar entre contas parecidas, o nome da conta pisca na cor dela. */
  .current.flash {
    border-radius: 0 8px 8px 0;
    animation: flash 1.4s ease-out;
  }

  @keyframes flash {
    0%,
    35% {
      background: color-mix(in srgb, var(--acc) 22%, transparent);
    }
    100% {
      background: transparent;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .current.flash {
      animation: none;
    }
  }

  .alert {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    margin-left: 12px;
    padding: 4px 10px;
    border-radius: 8px;
    font-size: 13px;
    color: var(--warn-text);
    background: var(--warn-bg);
    border: 1px solid var(--warn-border);
  }

  .alert-btn {
    font: inherit;
    cursor: pointer;
  }

  .alert.danger {
    color: var(--danger);
    background: var(--danger-bg);
    border-color: color-mix(in srgb, var(--danger) 35%, transparent);
  }

  /* Tela dividida aberta: o botão fica aceso (clicar fecha a divisão). */
  .on {
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }

  .urgent {
    color: var(--danger);
    background: var(--danger-bg);
    border-color: color-mix(in srgb, var(--danger) 45%, transparent);
  }

  .urgent:hover {
    background: color-mix(in srgb, var(--danger) 18%, var(--bg));
  }

  .zoom {
    display: inline-flex;
    align-items: center;
    height: 30px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    overflow: hidden;
  }

  .zoom button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 100%;
    min-width: 28px;
    padding: 0 6px;
    border: 0;
    background: transparent;
    color: var(--text-muted);
  }

  .zoom button:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text);
  }

  .zoom button:disabled {
    opacity: 0.4;
  }

  .zoom .level {
    min-width: 46px;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }

  .zoom .level.changed {
    color: var(--text);
    font-weight: 600;
  }

  .pressed {
    background: var(--bg-hover);
    border-color: var(--border-strong);
  }

  .view-toggle {
    gap: 6px;
    white-space: nowrap;
  }

  .spacer {
    flex: 1;
    align-self: stretch;
  }

  /* Controles e textos não encolhem nem quebram: quem cede espaço é o nome da
     conta e o texto do alerta (com reticências e o texto completo no title). */
  .topbar > :global(*) {
    flex: none;
  }

  /* O alerta cede espaço antes do nome da conta (que tem teto próprio). */
  .topbar > .alert,
  .topbar > .spacer {
    flex: 0 1 auto;
    min-width: 0;
  }

  .topbar > .current {
    flex: 0 1 auto;
    min-width: 72px;
    max-width: 240px;
  }

  .topbar > .alert {
    flex-shrink: 1000;
  }

  .topbar > .spacer {
    flex-grow: 1;
  }

  .search,
  kbd,
  .current,
  .alert {
    white-space: nowrap;
  }

  .name,
  .alert-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .current :global(*),
  .alert > :global(svg) {
    flex: none;
  }

  .current .name {
    flex: 0 1 auto;
  }

  /* Janela estreita: a busca vira só ícone (o atalho continua no title). */
  @media (max-width: 1180px) {
    .search > span,
    .search > kbd {
      display: none;
    }
  }
</style>
