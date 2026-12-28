<script lang="ts">
  import { onMount } from "svelte";
  import { X } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import { api, type ServiceView, type MailRelay, type RelayAction, type RelayView } from "../api";
  import Modal from "../Modal.svelte";
  let { service, onclose }: { service: ServiceView; onclose: () => void } = $props();
  let view = $state<RelayView | null>(null);
  let custom = $state(false);
  let profile = $state<MailRelay>({ host: "", port: 465, starttls: false, user: "" });
  let password = $state("");
  let testing = $state(false);
  let busy = $state(false);
  let error = $state("");
  let success = $state("");
  const known = $derived(
    view?.custom &&
      profile.host === view.custom.host &&
      profile.port === view.custom.port &&
      profile.starttls === view.custom.starttls &&
      profile.user === view.custom.user,
  );
  const ready = $derived(
    !!view &&
      (!custom || (profile.host.trim() && profile.port > 0 && profile.user.trim() && (password || known))),
  );
  function load(v: RelayView) {
    view = v;
    custom = !!v.custom;
    profile = { ...(v.custom ?? v.automatic) };
    password = "";
  }
  async function run(action: RelayAction) {
    if (busy) return;
    busy = true;
    testing = action.kind === "test";
    error = success = "";
    try {
      const next = await api.mailRelay(service, action);
      if (testing) success = t("Conexão segura e login confirmados. Nenhum e-mail foi enviado.");
      else {
        load(next);
        if (action.kind !== "view") success = t("Servidor de envio salvo neste computador.");
      }
    } catch (e) {
      error = String(e);
    } finally {
      busy = testing = false;
    }
  }
  onMount(() => {
    void run({ kind: "view" });
  });
</script>

<Modal label={t("Servidor de envio (SMTP)")} {onclose} width={490}>
  <div class="line">
    <h2>{t("Servidor de envio (SMTP)")}</h2>
    <button class="icon-btn" aria-label={t("Fechar")} onclick={onclose}><X size={16} /></button>
  </div>
  <p>{t("Remetente")} · {service.mail?.user}</p>
  {#if view}
    <form
      oninput={() => {
        error = success = "";
      }}
      onsubmit={(e) => {
        e.preventDefault();
        if (ready)
          void run(
            custom
              ? { kind: "save", relay: { ...profile }, password: password || null }
              : { kind: "automatic" },
          );
      }}
    >
      <fieldset disabled={busy}>
        <label class="line"
          ><input type="checkbox" bind:checked={custom} onchange={() => (password = "")} />{t(
            "Usar um SMTP personalizado",
          )}</label
        >
        {#if custom}
          <label class="field"
            >{t("Servidor SMTP")}<input
              class="input"
              required
              maxlength="253"
              placeholder="smtp.example.org"
              autocomplete="off"
              bind:value={profile.host}
              oninput={() => (password = "")}
            /></label
          >
          <div class="pair">
            <label class="field"
              >{t("Porta")}<input
                class="input"
                type="number"
                required
                min="1"
                max="65535"
                bind:value={profile.port}
                oninput={() => (password = "")}
              /></label
            >
            <label class="field"
              >{t("Segurança")}<select
                class="input"
                bind:value={profile.starttls}
                onchange={() => (password = "")}
              >
                <option value={false}>{t("TLS direto")}</option><option value={true}>STARTTLS</option>
              </select></label
            >
          </div>
          <label class="field"
            >{t("Usuário SMTP")}<input
              class="input"
              autocomplete="username"
              required
              bind:value={profile.user}
              oninput={() => (password = "")}
            /></label
          >
          <label class="field"
            >{t("Senha SMTP")}<input
              class="input"
              type="password"
              autocomplete="new-password"
              required={!known}
              placeholder={known ? t("Em branco mantém a senha salva") : ""}
              bind:value={password}
            /></label
          >
          <small
            >{t(
              "A senha do IMAP nunca é usada neste servidor personalizado. Mudar servidor, porta, segurança ou usuário exige a senha do SMTP.",
            )}</small
          >
        {:else}
          <p>
            {view.automatic.host}:{view.automatic.port} · {view.automatic.starttls
              ? "STARTTLS"
              : t("TLS direto")}
          </p>
          <small>{t("O envio automático usa o servidor do provedor e o login do IMAP.")}</small>
        {/if}
        <small
          >{t(
            "Testar verifica a conexão e o login sem enviar e-mail. Mudar o servidor pode pausar envios já agendados.",
          )}</small
        >
        <div class="line">
          <button
            type="button"
            class="btn"
            disabled={!ready}
            onclick={() =>
              run({
                kind: "test",
                relay: custom ? { ...profile } : null,
                password: custom ? password || null : null,
              })}
          >
            {testing ? t("Testando…") : t("Testar conexão e login")}
          </button>
          <button class="btn btn-primary" disabled={!ready}>{t("Salvar")}</button>
        </div>
      </fieldset>
    </form>
  {:else if !busy && error}
    <button class="btn" onclick={() => run({ kind: "automatic" })}>{t("Restaurar servidor automático")}</button>
  {/if}
  {#if success}<p role="status">{success}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
</Modal>

<style>
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  h2 {
    margin: 0;
    font-size: 17px;
    min-width: 0;
    flex: 1;
  }
  fieldset {
    min-width: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 13px;
    margin: 0;
    padding: 0;
    border: 0;
  }
  .pair {
    display: grid;
    grid-template-columns: 1fr 1.5fr;
    gap: 10px;
  }
  p,
  small {
    font-size: 13px;
    color: var(--text-muted);
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .field,
  .input {
    min-width: 0;
  }
  [role="alert"] {
    color: var(--danger);
  }
</style>
