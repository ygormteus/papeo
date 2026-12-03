<script lang="ts">
  import { t } from "../i18n.svelte";
  import {
    OFFLINE_QUOTA_MB,
    UNDO_OPTIONS,
    accountQuota,
    api,
    errorMessage,
    snapQuota,
    totalQuotaFor,
    type MailOfflineFreed,
    type MailOfflineQuota,
    type MailOfflineUsage,
    type Snapshot,
  } from "../api";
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
  let diskFree = $state<number | null>(null);
  let offlineError = $state("");
  /** Desligar com mensagens guardadas pede confirmação. */
  let confirmOff = $state(false);
  /** Conta cujo "Apagar" espera o segundo clique. */
  let armedClear = $state<string | null>(null);
  async function loadUsage() {
    const report = await api.mailOfflineUsage().catch(() => null);
    usage = report?.accounts ?? [];
    diskFree = report?.diskFree ?? null;
  }
  $effect(() => {
    void settings.mailOffline;
    void settings.mailOfflineQuota;
    void loadUsage();
  });
  const storedTotal = $derived(usage.reduce((n, u) => n + u.messages, 0));
  const mb = (bytes: number) => (bytes / (1024 * 1024)).toLocaleString(undefined, { maximumFractionDigits: 1 });
  /** Tamanho legível: GB a partir de 1 GB. */
  const size = (bytes: number) =>
    bytes >= 1024 ** 3
      ? `${(bytes / 1024 ** 3).toLocaleString(undefined, { maximumFractionDigits: 1 })} GB`
      : `${mb(bytes)} MB`;
  const quotaLabel = (m: number) => (m >= 1024 ? `${m / 1024} GB` : `${m} MB`);

  // Espaço do e-mail sem rede (spec 49): modo, cotas, prévia do que sai (R7).
  const quota = $derived(settings.mailOfflineQuota);
  const usedOf = (id: string) => usage.find((u) => u.id === id);
  const usedTotal = $derived(usage.reduce((n, u) => n + u.bytes, 0));
  /** Bytes reservados somando todas as cotas (aviso de disco, R14). */
  const reserved = $derived(
    quota.mode === "total"
      ? snapQuota(quota.totalMb) * 1024 * 1024
      : mailAccounts.reduce((n, s) => n + accountQuota(quota, s.id) * 1024 * 1024, 0),
  );
  const diskShort = $derived(diskFree !== null && reserved > diskFree + usedTotal);
  /** Cota esperando confirmação, com o que ela tira. */
  let pending = $state<{ quota: MailOfflineQuota; freed: MailOfflineFreed[] } | null>(null);
  /** Muda ao cancelar: os seletores voltam a mostrar a cota em vigor. */
  let quotaView = $state(0);
  let previewSeq = 0;
  function cancelQuota() {
    pending = null;
    quotaView++;
  }
  const pendingMessages = $derived(pending?.freed.reduce((n, f) => n + f.messages, 0) ?? 0);
  const pendingBytes = $derived(pending?.freed.reduce((n, f) => n + f.bytes, 0) ?? 0);
  async function changeQuota(change: MailOfflineQuota) {
    // Cópia simples (sem o proxy reativo) para o comando.
    const next = $state.snapshot(change) as MailOfflineQuota;
    offlineError = "";
    pending = null;
    const seq = ++previewSeq;
    let freed: MailOfflineFreed[] = [];
    try {
      freed = await api.mailOfflineTrimPreview(next);
    } catch (err) {
      if (seq !== previewSeq) return;
      offlineError = errorMessage(err);
      quotaView++;
      return;
    }
    // Outra troca veio depois: vale a dela.
    if (seq !== previewSeq) return;
    if (freed.some((f) => f.messages > 0)) {
      pending = { quota: next, freed };
      return;
    }
    // Depois de salvar (ou falhar), os seletores mostram a cota em vigor.
    void run(api.setPreferences({ mailOfflineQuota: next })).finally(() => quotaView++);
  }
  function confirmQuota() {
    if (!pending) return;
    const next = $state.snapshot(pending.quota) as MailOfflineQuota;
    pending = null;
    // Depois de salvar (ou falhar), os seletores mostram a cota em vigor.
    void run(api.setPreferences({ mailOfflineQuota: next })).finally(() => quotaView++);
  }
  function setMode(mode: MailOfflineQuota["mode"]) {
    if (mode === quota.mode) return;
    // Ao trocar para o total, começa na menor cota em que caiba a soma das
    // cotas por conta (R2).
    const sum = mailAccounts.reduce((n, s) => n + accountQuota(quota, s.id), 0);
    void changeQuota({
      ...quota,
      mode,
      totalMb: mode === "total" ? totalQuotaFor(sum) : quota.totalMb,
    });
  }
  function setTotal(m: number) {
    void changeQuota({ ...quota, totalMb: m });
  }
  function setAccount(id: string, m: number) {
    void changeQuota({ ...quota, accounts: { ...quota.accounts, [id]: m } });
  }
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
        {t("Guarda neste computador, cifradas, as mensagens que você abre no leitor e, com o leitor aberto, a Caixa de Entrada da mais nova para a mais antiga até encher o espaço escolhido, com anexos de até 10 MB. Quando falta espaço, saem primeiro as que você nunca abriu. Fica fora do backup e da sincronização.")}
      </span>
      {#if confirmOff}
        <div class="confirm-off" role="alert">
          <span>{t("Desligar apaga as {n} mensagens guardadas de todas as contas.", { n: storedTotal })}</span>
          <button class="btn danger" onclick={() => toggleOffline(false)}>{t("Desligar e apagar")}</button>
          <button class="btn" onclick={() => (confirmOff = false)}>{t("Cancelar")}</button>
        </div>
      {/if}
      {#if settings.mailOffline && mailAccounts.length}
        {#key quotaView}<div class="quota">
          <label class="quota-line">
            <span>{t("Espaço")}</span>
            <select
              class="select"
              aria-label={t("Espaço para e-mail sem rede")}
              value={quota.mode}
              onchange={(e) => setMode(e.currentTarget.value as MailOfflineQuota["mode"])}
            >
              <option value="perAccount">{t("Por conta")}</option>
              <option value="total">{t("Total para todas as contas")}</option>
            </select>
            {#if quota.mode === "total"}
              <select
                class="select"
                aria-label={t("Cota total")}
                value={snapQuota(quota.totalMb)}
                onchange={(e) => setTotal(Number(e.currentTarget.value))}
              >
                {#each OFFLINE_QUOTA_MB as m (m)}<option value={m}>{quotaLabel(m)}</option>{/each}
              </select>
            {/if}
          </label>
          {#if quota.mode === "total"}
            {@const limit = snapQuota(quota.totalMb) * 1024 * 1024}
            <progress class="bar" max={limit} value={Math.min(usedTotal, limit)} aria-label={t("Uso do espaço total")}></progress>
            <span class="hint">{t("{used} de {limit}", { used: size(usedTotal), limit: quotaLabel(snapQuota(quota.totalMb)) })}</span>
          {/if}
          <ul class="sig-list">
            {#each mailAccounts as s (s.id)}
              {@const u = usedOf(s.id)}
              {@const own = accountQuota(quota, s.id)}
              <li class="quota-account">
                <span class="sig-name">{s.name}</span>
                <span class="sig-text">
                  {#if quota.mode === "total"}
                    {t("{n} mensagens, {mb} MB", { n: u?.messages ?? 0, mb: mb(u?.bytes ?? 0) })}
                  {:else}
                    {t("{n} mensagens, {used} de {limit}", { n: u?.messages ?? 0, used: size(u?.bytes ?? 0), limit: quotaLabel(own) })}
                  {/if}
                  {#if u?.full}<span class="warn">· {t("Limite de 10.000 mensagens atingido")}</span>{/if}
                </span>
                {#if quota.mode === "perAccount"}
                  <select
                    class="select"
                    aria-label={t("Cota de {conta}", { conta: s.name })}
                    value={own}
                    onchange={(e) => setAccount(s.id, Number(e.currentTarget.value))}
                  >
                    {#each OFFLINE_QUOTA_MB as m (m)}<option value={m}>{quotaLabel(m)}</option>{/each}
                  </select>
                {/if}
                {#if u}
                  <button class="btn" class:danger={armedClear === s.id} onclick={() => clearAccount(s.id)}>
                    {armedClear === s.id ? t("Clique de novo para apagar") : t("Apagar mensagens guardadas")}
                  </button>
                {/if}
              </li>
              {#if quota.mode === "perAccount"}
                <progress class="bar" max={own * 1024 * 1024} value={Math.min(u?.bytes ?? 0, own * 1024 * 1024)} aria-label={t("Uso de {conta}", { conta: s.name })}></progress>
              {/if}
            {/each}
          </ul>
          {#if diskShort}
            <span class="hint warn" role="status">{t("Não há espaço livre no disco para toda a cota.")}</span>
          {/if}
          {#if pending}
            <div class="confirm-off" role="alert">
              <span>
                {t("A nova cota apaga {n} mensagens guardadas ({size}): as adiantadas que você não abriu e depois as lidas há mais tempo.", { n: pendingMessages, size: size(pendingBytes) })}
              </span>
              <button class="btn danger" onclick={confirmQuota}>{t("Apagar e mudar")}</button>
              <button class="btn" onclick={cancelQuota}>{t("Cancelar")}</button>
              <ul class="freed">
                {#each pending.freed.filter((f) => f.messages > 0) as f (f.id)}
                  <li>
                    {t("{conta}: {n} mensagens, {size}", {
                      conta: snap.services.find((x) => x.id === f.id)?.name ?? f.id,
                      n: f.messages,
                      size: size(f.bytes),
                    })}
                  </li>
                {/each}
              </ul>
            </div>
          {/if}
        </div>{/key}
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
  .row.offline {
    /* A chave fica ao lado do título, mesmo com o bloco da cota aberto. */
    align-items: flex-start;
  }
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
  .quota {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 10px;
  }
  .quota-line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    font-size: 13px;
  }
  .quota-account {
    flex-wrap: wrap;
  }
  .quota-account .sig-text {
    /* O uso diante da cota quebra a linha em vez de sumir. */
    white-space: normal;
    min-width: 8em;
  }
  .bar {
    width: 100%;
    height: 6px;
    accent-color: var(--accent);
  }
  .warn,
  .hint.warn {
    color: var(--danger);
  }
  .freed {
    flex-basis: 100%;
    margin: 0;
    padding-left: 18px;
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
