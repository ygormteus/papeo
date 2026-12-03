<script lang="ts">
  import { t } from "../i18n.svelte";
  import { LOCK_OPTIONS, PREVIEW_OPTIONS, api, isMac, isWindows, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { ShieldCheck } from "@lucide/svelte";
  import Switch from "../Switch.svelte";
  import UsageList from "../UsageList.svelte";

  // Estado compartilhado (sessões antigas, mensagem, diálogos) fica em Settings.svelte.
  let {
    snap,
    run,
    orphans,
    message,
    setLock,
    onpin,
    onconfirmorphans,
  }: {
    snap: Snapshot;
    run: Run;
    orphans: number | null;
    message: string;
    setLock: (enabled: boolean, afterMinutes?: number) => void;
    onpin: (mode: "create" | "change" | "remove") => void;
    onconfirmorphans: () => void;
  } = $props();
  const settings = $derived(snap.settings);

  const systemName = $derived(isMac ? t("Touch ID ou a senha do Mac") : t("o Windows Hello"));
</script>

<section class="card sset" aria-labelledby="s-privacy">
  <h2 id="s-privacy"><ShieldCheck size={18} /> {t("Privacidade")}</h2>

  <div class="row">
    <div class="text">
      <span class="label">{t("Prévia nas notificações")}</span>
      <span class="hint">
        {t("O que aparece na tela bloqueada e na central de notificações do sistema.")}
      </span>
    </div>
    <div class="segmented" role="radiogroup" aria-label={t("Prévia nas notificações")}>
      {#each PREVIEW_OPTIONS as option (option.value)}
        <button
          role="radio"
          aria-checked={settings.notificationPreview === option.value}
          class:selected={settings.notificationPreview === option.value}
          onclick={() => run(api.setPreferences({ notificationPreview: option.value }))}
        >
          {t(option.label)}
        </button>
      {/each}
    </div>
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Bloquear o Papeo")}</span>
      <span class="hint">
        {#if snap.lockMethod === "pin"}
          {t("Pede o PIN do Papeo ao abrir e depois do tempo escolhido.")}
        {:else if snap.lockMethod === "system"}
          {t("Pede {sistema} ao abrir e depois do tempo escolhido.", { sistema: systemName })}
        {:else}
          {isMac
            ? t("Este computador não tem senha no Mac: crie um PIN do Papeo abaixo.")
            : t("Este computador não tem Windows Hello: crie um PIN do Papeo abaixo.")}
        {/if}
      </span>
    </div>
    <div class="choices">
      <select
        class="input select"
        aria-label={t("Quando bloquear")}
        value={settings.lock.afterMinutes}
        disabled={!settings.lock.enabled}
        onchange={(e) => setLock(true, Number(e.currentTarget.value))}
      >
        {#each LOCK_OPTIONS as option (option.minutes)}
          <option value={option.minutes}>{t(option.label)}</option>
        {/each}
      </select>
      <Switch
        checked={settings.lock.enabled}
        label={t("Bloquear o Papeo")}
        disabled={!snap.lockAvailable && !settings.lock.enabled}
        onchange={(v) => setLock(v)}
      />
    </div>
  </div>

  {#if !snap.systemAuth || snap.lockMethod === "pin"}
    <div class="row">
      <div class="text">
        <span class="label">{t("PIN do Papeo")}</span>
        <span class="hint">
          {#if snap.lockMethod === "pin"}
            {snap.systemAuth
              ? t("Um PIN ou senha só do Papeo, pedido no lugar de {sistema}.", { sistema: systemName })
              : t("Um PIN ou senha só do Papeo, pedido no lugar da autenticação do sistema.")}
          {:else if isWindows}
            {t("Sem câmera ou leitor de digital? O PIN do Windows já ativa o Windows Hello. Ou use um PIN só do Papeo.")}
          {:else}
            {t("Um PIN ou senha só do Papeo para bloquear o app.")}
          {/if}
        </span>
      </div>
      <div class="choices">
        {#if snap.lockMethod === "pin"}
          <button class="btn" onclick={() => onpin("change")}>{t("Trocar…")}</button>
          <button class="btn" onclick={() => onpin("remove")}>{t("Remover…")}</button>
        {:else}
          {#if isWindows}
            <button class="btn" onclick={() => run(api.openSigninSettings())}>{t("PIN do Windows")}</button>
          {/if}
          <button class="btn" onclick={() => onpin("create")}>{t("Criar PIN…")}</button>
        {/if}
      </div>
    </div>
  {/if}

  <div class="row">
    <div class="text">
      <span class="label">{t("Esconder em capturas e compartilhamento de tela")}</span>
      <span class="hint">{t("Em chamadas e gravações, a janela do Papeo aparece vazia.")}</span>
    </div>
    <Switch
      checked={settings.protectScreen}
      label={t("Esconder em capturas de tela")}
      onchange={(v) => run(api.setPreferences({ protectScreen: v }))}
    />
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Sessões antigas no computador")}</span>
      <span class="hint">
        {#if orphans === null}
          {t("Logins de serviços que não estão mais na lista (ex.: depois de restaurar um backup).")}
        {:else if orphans === 0}
          {t("Nenhuma sessão antiga guardada.")}
        {:else}
          {orphans === 1
            ? t("1 login antigo de serviços que não estão mais na lista.")
            : t("{n} logins antigos de serviços que não estão mais na lista.", { n: orphans })}
        {/if}
      </span>
    </div>
    <button class="btn" onclick={onconfirmorphans} disabled={!orphans}>{t("Apagar…")}</button>
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Tempo de uso")}</span>
      <span class="hint">
        {t("Conta quanto tempo você passa em cada conta, só com o Papeo em primeiro plano e você mexendo no computador. Fica só neste computador, por 7 dias, e aparece também no Início.")}
      </span>
    </div>
    <Switch
      checked={settings.usageTracking}
      label={t("Tempo de uso")}
      onchange={(v) => run(api.setPreferences({ usageTracking: v }))}
    />
  </div>
  <UsageList {snap} onerror={(e) => run(Promise.reject(e))} />
  {#if message}<p class="message" role="status">{message}</p>{/if}
</section>
