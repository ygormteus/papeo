<script lang="ts">
  import { ArrowLeft, Check, CirclePlus, X } from "@lucide/svelte";
  import { tick } from "svelte";
  import Modal from "./Modal.svelte";
  import { discord, networks, type Network } from "./social";
  import ServiceFeatures from "./ServiceFeatures.svelte";
  import ServiceAvatar from "./ServiceAvatar.svelte";
  import { t } from "./i18n.svelte";
  import {
    KIND_META,
    MAIL_PRESETS,
    OUTLOOK_WORK_URL,
    TEAMS_PERSONAL_URL,
    errorMessage,
    needsUrl,
    presetForAddress,
    webmailFor,
    type ServiceKind,
  } from "./api";

  let {
    preferReader,
    onclose,
    onsubmit,
  }: {
    preferReader: boolean;
    onclose: () => void;
    /** `reader`: conta de e-mail aberta no leitor do Papeo (IMAP) em vez do
     *  site; `mail`: servidor e usuário para configurar em seguida. */
    onsubmit: (
      kind: ServiceKind,
      name: string,
      url: string,
      reader: boolean,
      mail?: { host: string; user: string },
      files?: boolean,
    ) => Promise<void>;
  } = $props();

  // Outro e-mail: endereço e provedor (o IMAP vem a seguir); o webmail só
  // serve para "Abrir no site".
  let address = $state("");
  let presetId = $state("");
  let presetTouched = $state(false);
  const preset = $derived(MAIL_PRESETS.find((p) => p.id === presetId));
  const addressOk = $derived(/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(address.trim()));

  function guessPreset() {
    if (presetTouched) return;
    presetId = presetForAddress(address)?.id ?? "";
  }

  const kinds: ServiceKind[] = ["whatsapp", "telegram", "discord", "slack", "teams", "nextcloud", "gmail", "outlook", "email", "custom"];
  let kind = $state<ServiceKind>("whatsapp");
  let social = $state<Network | null>(null);
  let direct = $state(true);

  function chooseNetwork(network: Network) {
    social = network;
    kind = "custom";
    openAs = null;
    void next();
  }
  let name = $state("");
  let url = $state("");
  /** Outlook de trabalho ou escola (Microsoft 365) em vez do pessoal. */
  let outlookWork = $state(false);
  let teamsPersonal = $state(false);
  let error = $state("");
  let busy = $state(false);
  /** E-mail: abrir pelo site ou pelo leitor do Papeo (a pessoa escolhe). */
  // O WhatsApp experimental continua exigindo uma escolha explícita.
  const openAsFor = (k: ServiceKind): "site" | "reader" | null =>
    k === "whatsapp" ? "site" : preferReader && ["gmail", "outlook", "email", "nextcloud"].includes(k) ? "reader" : null;
  let openAs = $state<"site" | "reader" | null>(openAsFor("whatsapp"));
  const isMail = $derived(kind === "gmail" || kind === "outlook" || kind === "email");
  /** Pode abrir no leitor do Papeo (e-mail por IMAP, Talk pela API,
   *  WhatsApp pela conexão nativa). */
  const offersReader = $derived(isMail || kind === "nextcloud" || kind === "whatsapp");
  /** Nextcloud pelo site: conectar também os arquivos (spec 51, R36). */
  let files = $state(true);

  // Dois passos (spec 51, R35): a escolha do serviço e, depois, só o
  // formulário dele.
  let step = $state<1 | 2>(1);
  let content = $state<HTMLElement>();

  async function next() {
    step = 2;
    error = "";
    await tick();
    content?.scrollTo(0, 0);
    content?.querySelector<HTMLElement>("input:not([type=checkbox]), select")?.focus();
  }

  async function back() {
    step = 1;
    error = "";
    busy = false;
    await tick();
    if (social) {
      const previous = social.name;
      social = null;
      const socialButton = [...(content?.querySelectorAll<HTMLButtonElement>("[data-network]") ?? [])]
        .find((button) => button.dataset.network === previous);
      socialButton?.focus();
    } else content?.querySelector<HTMLElement>("input[name=kind]:checked")?.focus();
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (step === 1) {
      void next();
      return;
    }
    if (offersReader && !openAs) {
      error = t("Escolha como abrir a conta: pelo site ou pelo leitor do Papeo.");
      return;
    }
    const reader = offersReader && openAs === "reader";
    if (kind === "email") {
      if (!addressOk) {
        error = t("Informe o endereço de e-mail.");
        return;
      }
      const site = url.trim() || webmailFor(address, preset);
      if (!site) {
        error = t("Informe o endereço do webmail.");
        return;
      }
      busy = true;
      error = "";
      try {
        await onsubmit(kind, name.trim(), site, reader, {
          host: preset?.host ?? "",
          user: address.trim(),
        });
      } catch (err) {
        error = errorMessage(err);
        busy = false;
      }
      return;
    }
    if (!social && needsUrl(kind) && !url.trim()) {
      error = t("Informe o endereço do site.");
      return;
    }
    busy = true;
    error = "";
    try {
      const site = social ? social.url : kind === "discord" && direct ? discord.url : needsUrl(kind)
        ? url.trim()
        : kind === "outlook" && outlookWork
          ? OUTLOOK_WORK_URL
          : kind === "teams" && teamsPersonal
            ? TEAMS_PERSONAL_URL
            : "";
      await onsubmit(kind, name.trim(), site, reader, undefined, kind === "nextcloud" && !reader && files);
    } catch (err) {
      error = errorMessage(err);
      busy = false;
    }
  }
</script>

<Modal {onclose} label={t("Adicionar serviço")} width={600} flush>
  <form onsubmit={submit}>
    <header class="head">
      {#if step === 1}
        <span class="head-icon" aria-hidden="true"><CirclePlus size={20} /></span>
        <div class="head-text">
          <h2>{t("Adicionar serviço")}</h2>
          <p>{t("Cada serviço tem sessão própria: dá para ter duas contas do mesmo mensageiro.")}</p>
        </div>
      {:else}
        <span class="head-avatar" aria-hidden="true"><ServiceAvatar service={{ kind, url: social?.url }} size={40} /></span>
        <div class="head-text">
          <h2>{t("Adicionar {tipo}", { tipo: social?.name ?? t(KIND_META[kind].label) })}</h2>
          <p>{social ? t("Mensagens no site oficial") : t(KIND_META[kind].hint)}</p>
        </div>
      {/if}
      <button type="button" class="close" onclick={onclose} aria-label={t("Fechar")}><X size={18} /></button>
    </header>

    <div class="content" bind:this={content}>
    {#if step === 1}
    <fieldset class="kinds">
      <legend class="sr-only">{t("Tipo de serviço")}</legend>
      {#each kinds as k (k)}
        <!-- Clique (não as setas) escolhe e avança; pelo teclado, as setas
             escolhem e Enter ou "Continuar" avançam. -->
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
        <label
          class="kind"
          class:selected={kind === k}
          onclick={(e) => {
            if (e.detail === 0) return;
            if (kind !== k) openAs = openAsFor(k);
            kind = k;
            void next();
          }}
        >
          <!-- svelte-ignore a11y_autofocus -->
          <input
            type="radio"
            name="kind"
            value={k}
            bind:group={kind}
            onchange={() => {
              openAs = openAsFor(k);
              error = "";
            }}
            class="sr-only"
            autofocus={k === "whatsapp"}
          />
          <ServiceAvatar service={{ kind: k }} size={30} />
          {#if kind === k}<span class="check" aria-hidden="true"><Check size={12} strokeWidth={3} /></span>{/if}
          <span class="kind-label">{t(KIND_META[k].label)}</span>
          <span class="kind-hint">{t(KIND_META[k].hint)}</span>
        </label>
      {/each}
    </fieldset>
    <div class="network-head"><strong>{t("Redes e mensagens")}</strong><span>{t("Em teste")}</span></div>
    <div class="kinds">
      {#each networks as network (network.url)}
        <button type="button" class="kind network" data-network={network.name} onclick={() => chooseNetwork(network)}>
          <ServiceAvatar service={{ kind: "custom", url: network.url }} size={28} />
          <span class="kind-label">{network.name}</span>
        </button>
      {/each}
    </div>
    {:else}

    {#if social}
      <div class="network-info">
        <strong>{social.url}</strong>
        <p>{t("Entre no site oficial. Se ele não aceitar o login aqui, use Abrir no navegador no menu de mensagens.")}</p>
      </div>
    {:else if kind === "discord"}
      <label class="choice"><input type="checkbox" bind:checked={direct} /> {t("Abrir nas mensagens diretas")}</label>
    {:else if kind === "email"}
      <div class="field">
        <label for="svc-address">{t("Seu e-mail")}</label>
        <!-- svelte-ignore a11y_autofocus -->
        <input
          id="svc-address"
          class="input"
          type="email"
          bind:value={address}
          oninput={guessPreset}
          placeholder={t("voce@seudominio.com.br")}
          autocomplete="email"
          autofocus
        />
      </div>
      <div class="field">
        <label for="svc-preset">{t("Provedor")}</label>
        <select
          id="svc-preset"
          class="input"
          bind:value={presetId}
          onchange={() => (presetTouched = true)}
        >
          <option value="">{t("Outro (informo o servidor IMAP)")}</option>
          {#each MAIL_PRESETS as p (p.id)}<option value={p.id}>{p.label}</option>{/each}
        </select>
        <p class="note">
          {#if openAs === "reader"}
            {preset?.note ? t(preset.note) : t("O Papeo lê e envia pelo IMAP, sem abrir o site. A senha vem no próximo passo.")}
          {:else}
            {t("O provedor ajuda a achar o webmail e, no leitor do Papeo, o servidor IMAP.")}
          {/if}
        </p>
      </div>
      <div class="field">
        <label for="svc-url">{t("Webmail")} {#if openAs !== "site"}<span class="muted">{t("(opcional, para abrir no site)")}</span>{/if}</label>
        <input
          id="svc-url"
          class="input"
          bind:value={url}
          placeholder={webmailFor(address, preset).replace(/^https:\/\//, "").replace(/\/$/, "") ||
            "webmail.seudominio.com.br"}
        />
      </div>
    {:else if needsUrl(kind)}
      <div class="field">
        <label for="svc-url">{t("Endereço")}</label>
        <!-- svelte-ignore a11y_autofocus -->
        <input
          id="svc-url"
          class="input"
          bind:value={url}
          placeholder={kind === "nextcloud" ? t("cloud.suaempresa.com.br") : t("app.exemplo.com")}
          autofocus
        />
        {#if kind === "nextcloud"}
          <p class="note">{t("O endereço do seu Nextcloud (o mesmo que você abre no navegador). O Papeo abre direto no Talk.")}</p>
        {/if}
        {#if url.trim().toLowerCase().startsWith("http://")}
          <p class="warn" role="note">
            {t("Endereço sem criptografia (http): mensagens e senhas podem ser lidas por quem estiver na mesma rede. Prefira https.")}
          </p>
        {/if}
      </div>
    {:else if kind === "outlook"}
      <fieldset class="account">
        <legend>{t("Tipo de conta")}</legend>
        <label class="choice">
          <input type="radio" name="outlook-account" value={false} bind:group={outlookWork} />
          <span>{t("Pessoal")} <span class="muted">{t("(Outlook.com, Hotmail, Live)")}</span></span>
        </label>
        <label class="choice">
          <input type="radio" name="outlook-account" value={true} bind:group={outlookWork} />
          <span>{t("Trabalho ou escola")} <span class="muted">{t("(Microsoft 365)")}</span></span>
        </label>
      </fieldset>
      <p class="note">
        {t("Para receber avisos de e-mails novos, ligue no Outlook: Configurações → Geral → Notificações → Notificações da área de trabalho.")}
      </p>
    {:else if kind === "teams"}
      <fieldset class="account">
        <legend>{t("Tipo de conta")}</legend>
        <label class="choice">
          <input type="radio" name="teams-account" value={false} bind:group={teamsPersonal} />
          <span>{t("Trabalho ou escola")} <span class="muted">{t("(Microsoft 365)")}</span></span>
        </label>
        <label class="choice">
          <input type="radio" name="teams-account" value={true} bind:group={teamsPersonal} />
          <span>{t("Pessoal")} <span class="muted">{t("(Teams gratuito)")}</span></span>
        </label>
      </fieldset>
    {:else if kind === "gmail"}
      <p class="note">
        {t("Para receber avisos de e-mails novos, ligue no Gmail: Configurações → Ver todas as configurações → Notificações da área de trabalho.")}
      </p>
    {/if}

    {#if offersReader}
      <fieldset class="account open-as">
        <legend>{t("Abrir como")}</legend>
        {#if preferReader}
          <p class="note">{t("O leitor usa menos memória porque dispensa o site aberto.")}</p>
        {/if}
        <label class="choice">
          <input type="radio" name="open-as" value="site" bind:group={openAs} />
          <span>
            {t("Site")} <span class="muted">{t("(como no navegador; entra com o login de sempre)")}</span>
          </span>
        </label>
        <label class="choice">
          <input type="radio" name="open-as" value="reader" bind:group={openAs} />
          <span>
            {t("Leitor do Papeo")}
            <span class="muted">
              {kind === "nextcloud"
                ? t("(só o Talk, mais leve; você aprova o acesso no navegador)")
                : kind === "whatsapp"
                  ? t("(experimental: só as conversas, mais leve; vincula como aparelho conectado)")
                  : t("(IMAP: mais leve; pede servidor e senha, no Gmail uma senha de app)")}
            </span>
          </span>
        </label>
        {#if kind === "nextcloud"}
          <p class="note">{t("Dá para trocar depois pelo botão \"Abrir no site\" no leitor.")}</p>
          {#if openAs === "site"}
            <label class="choice files">
              <input type="checkbox" bind:checked={files} />
              <span>
                {t("Também usar meus arquivos do Nextcloud no Papeo")}
                <span class="muted">{t("(você aprova o acesso no navegador; os arquivos ficam em Arquivos, na barra lateral)")}</span>
              </span>
            </label>
          {:else if openAs === "reader"}
            <p class="note">{t("Os arquivos desta conta também ficam em Arquivos, na barra lateral.")}</p>
          {/if}
        {:else if kind === "whatsapp"}
          <p class="note">{t("O leitor não é oficial do WhatsApp; o aviso completo aparece antes de vincular. Dá para trocar depois pelo botão da barra.")}</p>
        {:else}
          <p class="note">{t("Dá para trocar depois: botão direito na conta → \"E-mail por IMAP…\" ou \"Abrir no site\" no leitor.")}</p>
        {/if}
      </fieldset>
    {/if}

    <ServiceFeatures {kind} reader={openAs === "reader"} pilot={!!social} />
    <div class="field">
      <label for="svc-name">{t("Nome")} <span class="muted">{t("(opcional)")}</span></label>
      <input
        id="svc-name"
        class="input"
        bind:value={name}
        placeholder={social ? social.name : kind === "custom"
          ? t("Ex.: Slack da empresa")
          : kind === "email"
            ? t("Ex.: E-mail da empresa")
            : t("Ex.: {tipo} trabalho", { tipo: t(KIND_META[kind].label) })}
      />
    </div>

    {/if}

    {#if error}<p class="error" role="alert">{error}</p>{/if}
    </div>

    <div class="actions">
      {#if step === 1}
        <button type="button" class="btn" onclick={onclose}>{t("Cancelar")}</button>
        <button type="submit" class="btn btn-primary">{t("Continuar")}</button>
      {:else}
        <button type="button" class="btn back" onclick={back}><ArrowLeft size={15} /> {t("Voltar")}</button>
        <button type="submit" class="btn btn-primary" disabled={busy || (offersReader && !openAs)}>{busy ? t("Adicionando…") : t("Adicionar")}</button>
      {/if}
    </div>
  </form>
</Modal>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 20px 20px 18px 24px;
    border-bottom: 1px solid var(--border);
  }

  .head-icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 40px;
    height: 40px;
    border-radius: 11px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--text-muted);
  }

  .head-text {
    flex: 1;
    min-width: 0;
  }

  h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }

  .head-text p {
    margin: 2px 0 0;
    font-size: 13px;
    color: var(--text-muted);
  }

  .close {
    display: grid;
    place-items: center;
    flex: none;
    align-self: flex-start;
    width: 32px;
    height: 32px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text-muted);
  }

  .close:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  .content {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 20px 24px;
    max-height: min(62vh, 560px);
    overflow-y: auto;
  }

  .muted {
    color: var(--text-muted);
    font-weight: 400;
  }

  .kinds {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
    margin: 0;
    padding: 0;
    border: 0;
  }

  @media (max-width: 560px) {
    .kinds {
      grid-template-columns: repeat(2, 1fr);
    }
  }

  .kind {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    padding: 14px 12px 12px;
    border: 1px solid var(--border);
    border-radius: 12px;
    cursor: pointer;
    transition:
      border-color 0.12s,
      background 0.12s;
  }

  .network-head { margin: 20px 0 10px; display: flex; gap: 9px; align-items: center; font-size: 13px; }
  .network-head span { color: var(--text-muted); font-size: 11px; }
  .network { align-items: center; flex-direction: row; gap: 8px; padding: 10px; text-align: left; background: transparent; color: inherit; font: inherit; }
  .network-info { font-size: 13px; line-height: 1.5; overflow-wrap: anywhere; }
  .network-info p { color: var(--text-muted); margin: 4px 0; }
  .kind:hover {
    background: var(--bg-hover);
  }

  .kind.selected {
    border-color: var(--text);
    background: var(--bg-subtle);
  }

  .kind:has(:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .kind :global(.avatar) {
    margin-bottom: 8px;
  }

  .check {
    position: absolute;
    top: 10px;
    right: 10px;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: var(--text);
    color: var(--bg);
  }

  .kind-label {
    font-weight: 550;
  }

  .kind-hint {
    font-size: 11.5px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .error {
    margin: 0;
    color: var(--danger);
  }

  .note {
    margin: 6px 0 0;
    font-size: 12.5px;
    color: var(--text-muted);
  }

  .account {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
    margin: 0;
    padding: 0;
    border: 0;
  }

  .account legend {
    width: 100%;
    margin-bottom: 6px;
    font-size: 13px;
    font-weight: 600;
  }

  .choice {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13.5px;
    cursor: pointer;
  }

  .account + .note {
    margin: 0;
  }

  .warn {
    margin: 6px 0 0;
    padding: 8px 10px;
    border-radius: 8px;
    font-size: 13px;
    color: var(--warn-text);
    background: var(--warn-bg);
    border: 1px solid var(--warn-border);
  }

  .head-avatar {
    flex: none;
    display: grid;
  }

  .choice.files {
    align-items: flex-start;
    width: 100%;
    margin-top: 4px;
  }

  .choice.files input {
    margin-top: 3px;
  }

  .back {
    margin-right: auto;
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 14px 20px;
    border-top: 1px solid var(--border);
  }
</style>
