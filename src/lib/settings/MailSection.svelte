<script lang="ts">
  import { t } from "../i18n.svelte";
  import { UNDO_OPTIONS, api, errorMessage, type MailOfflineUsage, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { Mail } from "@lucide/svelte";
  import SignatureDialog from "../SignatureDialog.svelte";
  import Switch from "../Switch.svelte";

  let { snap, run }: { snap: Snapshot; run: Run } = $props();
  const settings = $derived(snap.settings);

  // Contas com o e-mail por IMAP: a assinatura de cada uma (spec 16).
  const mailAccounts = $derived(snap.services.filter((s) => s.mail));
  let signingId = $state<string | null>(null);
  const signing = $derived(snap.services.find((s) => s.id === signingId && s.mail) ?? null);

  // Ler e-mail sem rede (spec 42): uso por conta (R20) e confirmações (R19).
  let usage = $state<MailOfflineUsage[]>([]);
  let offlineError = $state("");
  /** Desligar com mensagens guardadas pede confirmação. */
  let confirmOff = $state(false);
  /** Conta cujo "Apagar" espera o segundo clique. */
  let armedClear = $state<string | null>(null);
  async function loadUsage() {
    usage = await api.mailOfflineUsage().catch(() => []);
  }
  $effect(() => {
    void settings.mailOffline;
    void loadUsage();
  });
  const storedTotal = $derived(usage.reduce((n, u) => n + u.messages, 0));
  const mb = (bytes: number) => (bytes / (1024 * 1024)).toLocaleString(undefined, { maximumFractionDigits: 1 });
  function toggleOffline(on: boolean) {
    offlineError = "";
    if (!on && storedTotal > 0 && !confirmOff) {
      confirmOff = true;
      return;
    }
    confirmOff = false;
    run(api.setPreferences({ mailOffline: on }));
  }
  async function clearAccount(id: string) {
    if (armedClear !== id) {
      armedClear = id;
      return;
    }
    armedClear = null;
    offlineError = "";
    try {
      await api.mailOfflineClear(id);
    } catch (err) {
      offlineError = errorMessage(err);
    }
    await loadUsage();
  }
</script>

<section class="card sset" aria-labelledby="s-mail">
  <h2 id="s-mail"><Mail size={18} /> {t("E-mail")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Desfazer envio")}</span>
      <span class="hint">
        {t("No leitor de e-mail do Papeo, o e-mail espera este tempo antes de sair, com o botão \"Desfazer\". Se o app fechar durante a espera, ele não é enviado e volta ao editor.")}
      </span>
    </div>
    <select
      class="select"
      aria-label={t("Desfazer envio")}
      value={settings.mailUndoSecs}
      onchange={(e) => run(api.setPreferences({ mailUndoSecs: Number(e.currentTarget.value) }))}
    >
      {#each UNDO_OPTIONS as option (option.secs)}
        <option value={option.secs}>{t(option.label)}</option>
      {/each}
    </select>
  </div>
  <div class="row">
    <div class="text">
      <span class="label">{t("Escrever e-mail")}</span>
      <span class="hint">
        {t("Em abas, o e-mail que você está escrevendo fica numa aba enquanto você lê outros. Em janela separada, o editor abre numa janela própria. O editor em aba também tem o botão \"Abrir em janela separada\".")}
      </span>
    </div>
    <select
      class="select"
      aria-label={t("Escrever e-mail")}
      value={settings.mailCompose}
      onchange={(e) => run(api.setPreferences({ mailCompose: e.currentTarget.value as "tab" | "window" }))}
    >
      <option value="tab">{t("Em abas no leitor")}</option>
      <option value="window">{t("Em janela separada")}</option>
    </select>
  </div>
  <div class="row">
    <div class="text">
      <span class="label">{t("Buscar e-mails no servidor pela busca global")}</span>
      <span class="hint">
        {t("Com 3 letras ou mais, a busca global (Ctrl/Cmd+Shift+F) pergunta à Caixa de Entrada e aos Enviados de cada conta. O texto vai só ao servidor da própria conta. Desligado, ela procura só nas listas guardadas neste computador.")}
      </span>
    </div>
    <Switch
      checked={settings.mailGlobalSearch}
      label={t("Buscar e-mails no servidor pela busca global")}
      onchange={(v) => run(api.setPreferences({ mailGlobalSearch: v }))}
    />
  </div>
  <div class="row">
    <div class="text">
      <span class="label">{t("Agrupar em conversas")}</span>
      <span class="hint">
        {t("No leitor de e-mail, as respostas de uma mesma conversa ficam numa linha só, com o número de mensagens. Vale para a lista de cada pasta, sem busca nem filtro.")}
      </span>
    </div>
    <Switch
      checked={settings.mailThreads}
      label={t("Agrupar em conversas")}
      onchange={(v) => run(api.setPreferences({ mailThreads: v }))}
    />
  </div>
  <div class="row offline">
    <div class="text">
      <span class="label">{t("Ler e-mail sem rede")}</span>
      <span class="hint">
        {t("Guarda neste computador, cifradas, as mensagens que você abre no leitor e as 20 mais novas da Caixa de Entrada, com anexos de até 10 MB: até 200 mensagens e 200 MB por conta, apagadas depois de 60 dias sem leitura. Fica fora do backup e da sincronização.")}
      </span>
      {#if confirmOff}
        <div class="confirm-off" role="alert">
          <span>{t("Desligar apaga as {n} mensagens guardadas de todas as contas.", { n: storedTotal })}</span>
          <button class="btn danger" onclick={() => toggleOffline(false)}>{t("Desligar e apagar")}</button>
          <button class="btn" onclick={() => (confirmOff = false)}>{t("Cancelar")}</button>
        </div>
      {/if}
      {#if usage.length}
        <ul class="sig-list">
          {#each usage as u (u.id)}
            {@const name = snap.services.find((s) => s.id === u.id)?.name ?? u.id}
            <li>
              <span class="sig-name">{name}</span>
              <span class="sig-text">{t("{n} mensagens, {mb} MB", { n: u.messages, mb: mb(u.bytes) })}</span>
              <button class="btn" class:danger={armedClear === u.id} onclick={() => clearAccount(u.id)}>
                {armedClear === u.id ? t("Clique de novo para apagar") : t("Apagar mensagens guardadas")}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
      {#if offlineError}<span class="hint err" role="alert">{offlineError}</span>{/if}
    </div>
    <!-- Enquanto pede confirmação, a chave continua ligada (o valor salvo). -->
    {#key confirmOff}
      <Switch checked={settings.mailOffline} label={t("Ler e-mail sem rede")} onchange={toggleOffline} />
    {/key}
  </div>
  <div class="row signatures">
    <div class="text">
      <span class="label">{t("Assinaturas")}</span>
      <span class="hint">
        {#if mailAccounts.length}
          {t("Entra sozinha nas mensagens novas, respostas e encaminhamentos de cada conta, no leitor de e-mail do Papeo.")}
        {:else}
          {t("Para usar assinatura, configure o e-mail numa conta de e-mail: clique com o botão direito nela e escolha \"E-mail por IMAP…\".")}
        {/if}
      </span>
      {#if mailAccounts.length}
        <ul class="sig-list">
          {#each mailAccounts as s (s.id)}
            <li>
              <span class="sig-name">{s.name}</span>
              <span class="sig-text">{s.mail?.signature ? s.mail.signature.split("\n")[0] : t("Sem assinatura")}</span>
              <button class="btn" onclick={() => (signingId = s.id)}>
                {s.mail?.signature ? t("Editar") : t("Criar")}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </div>
</section>
{#if signing}<SignatureDialog service={signing} onclose={() => (signingId = null)} />{/if}

<style>
  .offline .text {
    flex: 1;
    min-width: 0;
  }
  .confirm-off {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 8px;
    font-size: 13px;
    color: var(--danger);
  }
  .btn.danger {
    color: var(--danger);
    border-color: var(--danger);
  }
  .err {
    color: var(--danger);
  }
  .signatures .text {
    flex: 1;
    min-width: 0;
  }
  .sig-list {
    list-style: none;
    margin: 10px 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .sig-list li {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .sig-name {
    font-weight: 500;
    flex-shrink: 0;
  }
  .sig-text {
    flex: 1;
    min-width: 0;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
