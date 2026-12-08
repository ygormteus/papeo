<script lang="ts">
  // Tela Arquivos (spec 51, R2, R34, R36): o navegador do Nextcloud
  // ocupando a tela, com a conexão explicada enquanto a conta não tem os
  // arquivos ligados.
  import { onMount, untrack } from "svelte";
  import { Cloud, LoaderCircle, Plus } from "@lucide/svelte";
  import { api, errorMessage, onTalkLogin, type CloudAccount } from "../api";
  import { t } from "../i18n.svelte";
  import CloudBrowser from "./CloudBrowser.svelte";

  let {
    accountsKey,
    connect = null,
    onstarted,
    onadd,
  }: {
    /** Muda quando as contas Nextcloud mudam (relê a lista). */
    accountsKey: string;
    /** Conta recém-adicionada que deve começar a conexão ao abrir (R36). */
    connect?: string | null;
    /** A conexão de `connect` começou: o App esquece o pedido (não repete). */
    onstarted?: () => void;
    onadd: () => void;
  } = $props();

  let accounts = $state<CloudAccount[]>([]);
  let loaded = $state(false);
  /** A lista não veio (bloqueado, falha momentânea): não é "sem conta". */
  let failed = $state(false);
  let accountId = $state("");
  /** Conta com o login aberto no navegador (só uma por vez). */
  let connectingId = $state("");
  const connecting = $derived(connectingId !== "" && connectingId === accountId);
  /** O servidor recusou a senha de app desta conta: só então "Conectar de
   *  novo" aparece (R3). */
  let refused = $state(false);
  /** Muda a cada conexão refeita: o navegador recomeça e lista de novo. */
  let round = $state(0);
  let notice = $state("");
  let info = $state<{ text: string; action?: { label: string; run: () => void } } | null>(null);
  const account = $derived(accounts.find((a) => a.id === accountId));

  async function loadAccounts() {
    try {
      accounts = await api.cloudAccounts();
      failed = false;
    } catch (err) {
      // Mantém a lista anterior; sem ela, o aviso com "Tentar de novo".
      failed = true;
      notice = errorMessage(err);
    }
    if (!accounts.some((a) => a.id === accountId)) {
      accountId = accounts.find((a) => a.connected)?.id ?? accounts[0]?.id ?? "";
    }
    loaded = true;
  }

  // Lista relida quando contas entram ou saem; a recém-adicionada já
  // começa a conectar (uma vez).
  let started = "";
  $effect(() => {
    void accountsKey;
    const target = connect;
    untrack(() => {
      void loadAccounts().then(() => {
        if (!target || started === target) return;
        const a = accounts.find((x) => x.id === target);
        if (!a) return;
        started = target;
        accountId = target;
        onstarted?.();
        if (!a.connected) void connectCloud();
      });
    });
  });

  onMount(() => {
    const off = onTalkLogin((r) => {
      if (r.id !== connectingId) return;
      connectingId = "";
      if (r.ok) {
        refused = false;
        round++;
        void loadAccounts();
      }
      else if (r.error && r.id === accountId) notice = r.error;
    });
    return () => void off.then((f) => f());
  });

  // Mensagens de uma conta não ficam por cima de outra.
  $effect(() => {
    void accountId;
    untrack(() => {
      info = null;
      notice = "";
      refused = false;
    });
  });

  async function connectCloud() {
    if (!account) return;
    // Outro login aberto: cancela antes (um navegador por vez).
    if (connectingId && connectingId !== account.id) void api.cloudLoginCancel(connectingId);
    notice = "";
    const id = account.id;
    connectingId = id;
    try {
      await api.cloudLogin(id);
    } catch (err) {
      if (connectingId === id) connectingId = "";
      notice = errorMessage(err);
    }
  }

  function cancelConnect() {
    const id = connectingId;
    connectingId = "";
    if (id) void api.cloudLoginCancel(id);
  }

  async function disconnectCloud() {
    if (!account) return;
    try {
      await api.cloudLogout(account.id);
      await loadAccounts();
    } catch (err) {
      notice = errorMessage(err);
    }
  }
</script>

<div class="page">
  <div class="head">
    <div class="titles">
      <h1>{t("Arquivos")}</h1>
      <p class="sub">{t("Os arquivos do seu Nextcloud: abrir, enviar, organizar e compartilhar.")}</p>
    </div>
    {#if accounts.length > 1}
      <select bind:value={accountId} aria-label={t("Conta do Nextcloud")}>
        {#each accounts as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
      </select>
    {/if}
  </div>

  {#if notice}
    <p class="notice" role="alert">{notice}</p>
  {/if}

  {#if !loaded}
    <!-- Nada até a lista chegar (sem piscar a tela de conectar). -->
  {:else if failed && !accounts.length}
    <p><button class="btn" onclick={() => void loadAccounts()}>{t("Tentar de novo")}</button></p>
  {:else if !account}
    <section class="welcome card">
      <span class="badge" aria-hidden="true"><Cloud size={28} /></span>
      <h2>{t("Nenhuma conta Nextcloud no Papeo")}</h2>
      <p>{t("Adicione a sua conta Nextcloud para usar o Talk e os seus arquivos aqui.")}</p>
      <button class="btn btn-primary big" onclick={onadd}><Plus size={16} /> {t("Adicionar conta Nextcloud")}</button>
    </section>
  {:else if !account.connected}
    <section class="welcome card" aria-labelledby="files-welcome">
      <span class="badge" aria-hidden="true"><Cloud size={28} /></span>
      <h2 id="files-welcome">{t("Seus arquivos do Nextcloud no Papeo")}</h2>
      <p>
        {t("Conecte {nome} para abrir, enviar, organizar e compartilhar arquivos sem sair do Papeo. Planilhas, documentos e PDFs abrem no próprio Papeo e voltam salvos para a nuvem.", { nome: account.name })}
      </p>
      {#if connecting}
        <p class="wait" role="status"><LoaderCircle size={16} class="spin" /> {t("Aprove o acesso do Papeo na página que abriu no navegador…")}</p>
        <button class="btn" onclick={cancelConnect}>{t("Cancelar")}</button>
      {:else}
        <button class="btn btn-primary big" onclick={connectCloud}>{t("Conectar meus arquivos")}</button>
      {/if}
      <p class="fine">{t("O login acontece no navegador (com a verificação em duas etapas, se houver). O Papeo recebe uma senha de app que pode ser revogada nas configurações do Nextcloud.")}</p>
    </section>
  {:else}
    {#if info}
      <p class="info" role="status">
        {info.text}
        {#if info.action}<button class="link-btn" onclick={info.action.run}>{info.action.label}</button>{/if}
      </p>
    {/if}
    <!-- Senha de app recusada ou revogada no servidor (R3): só então. -->
    {#if connecting}
      <div class="reconnect" role="status">
        <span class="muted"><LoaderCircle size={14} class="spin" /> {t("Aprove o acesso do Papeo na página que abriu no navegador…")}</span>
        <button class="btn" onclick={cancelConnect}>{t("Cancelar")}</button>
      </div>
    {:else if refused}
      <div class="reconnect" role="alert">
        <span>{t("O Nextcloud recusou o acesso desta conta. Conecte de novo para voltar a ver os arquivos.")}</span>
        <button class="btn btn-primary" onclick={connectCloud}>{t("Conectar de novo")}</button>
      </div>
    {/if}
    <div class="frame">
      {#key `${account.id}:${round}`}
        <CloudBrowser
          id={account.id}
          onnotice={(text, action) => (info = { text, action })}
          onauth={(r) => (refused = r)}
        />
      {/key}
    </div>
    {#if account.site}
      <div class="links">
        <button class="link-btn" onclick={disconnectCloud}>{t("Desconectar os arquivos")}</button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .page {
    height: 100%;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 30px 32px 20px;
    overflow-y: auto;
  }

  .page > :global(*) {
    width: 100%;
    max-width: 1200px;
    margin-inline: auto;
  }

  .head {
    display: flex;
    align-items: flex-end;
    gap: 16px;
    flex-wrap: wrap;
  }

  .titles {
    flex: 1;
    min-width: 0;
  }

  h1 {
    margin: 0;
    font-size: 34px;
    font-weight: 500;
    letter-spacing: -0.02em;
  }

  .sub {
    margin: 4px 0 0;
    color: var(--text-muted);
    font-size: 16px;
  }

  select {
    height: 32px;
    max-width: 100%;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 13px;
  }

  .frame {
    flex: 1;
    min-height: 360px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    overflow: hidden;
  }

  .welcome {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    max-width: 560px;
    margin-top: 6vh;
    padding: 32px 28px;
    text-align: center;
  }

  .badge {
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    border-radius: 16px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    color: var(--accent);
  }

  h2 {
    margin: 4px 0 0;
    font-size: 20px;
    font-weight: 600;
  }

  .welcome p {
    margin: 0;
    color: var(--text-muted);
    line-height: 1.5;
  }

  .welcome .big {
    height: 40px;
    padding-inline: 20px;
    font-size: 15px;
  }

  .wait {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }

  .welcome .fine {
    font-size: 12.5px;
    color: var(--text-faint);
  }

  .notice {
    margin: 0;
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    background: var(--danger-bg);
    color: var(--danger);
  }

  .info {
    margin: 0;
    color: var(--text-muted);
  }

  .reconnect {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    padding: 10px 14px;
    border: 1px solid var(--warn-border);
    border-radius: var(--radius-sm);
    background: var(--warn-bg);
    color: var(--warn-text);
  }

  .links {
    display: flex;
    gap: 16px;
    flex-wrap: wrap;
    align-items: center;
    font-size: 13px;
  }

  .muted {
    color: var(--text-muted);
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .link-btn {
    border: 0;
    padding: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }

  .link-btn:hover {
    text-decoration: underline;
  }

  .page :global(.spin) {
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .page :global(.spin) {
      animation: none;
    }
  }

  @media (max-width: 720px) {
    .page {
      padding: 20px 16px 16px;
    }
  }
</style>
