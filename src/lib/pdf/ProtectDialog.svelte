<script lang="ts">
  // Proteção da cópia (spec 46 R15–R18, R21): manter a do original, sem
  // proteção (só liberado como dono, com confirmação) ou proteger com senha
  // nova, sempre AES-256. Enter confirma, Esc cancela (R27).
  import { tick, untrack } from "svelte";
  import Modal from "../Modal.svelte";
  import { t, tk } from "../i18n.svelte";
  import type { PdfPermissions, PdfProtect, PdfProtection } from "../api";
  import { passwordAsk } from "../pdfPassword.svelte";
  import { algorithmName } from "./protection";

  let {
    title,
    protection,
    signed = false,
    protectedSources = false,
    onconfirm,
    oncancel,
  }: {
    title: string;
    protection: PdfProtection | null;
    /** Documento assinado: trocar a proteção reescreve o arquivo (R21). */
    signed?: boolean;
    /** Resultado de "Juntar PDFs…" com arquivo que pedia senha: avisa e
     *  sugere proteger (R20). */
    protectedSources?: boolean;
    onconfirm: (protect: PdfProtect) => void;
    oncancel: () => void;
  } = $props();

  type Mode = "keep" | "none" | "new";
  const owner = $derived(!protection || protection.owner);
  /** Juntou arquivos protegidos e a cópia ainda não tem proteção. */
  const fromProtected = $derived(!protection && protectedSources);
  // svelte-ignore state_referenced_locally
  let mode = $state<Mode>(protection ? "keep" : protectedSources ? "new" : "none");
  /** RC4 ou AES-128 liberado como dono: refazer em AES-256 (marcado). */
  const upgradable = $derived(!!protection && protection.owner && protection.algorithm !== "aes-256" && protection.algorithm !== "unknown");
  /** A senha de abertura não se refaz igual em AES-256: fica como está. */
  const upgradeBlocked = $derived(upgradable ? (protection?.upgradeBlocked ?? null) : null);
  const canUpgrade = $derived(upgradable && !upgradeBlocked);
  let upgrade = $state(true);
  let confirmNone = $state(false);
  let user = $state("");
  let user2 = $state("");
  let ownerPw = $state("");
  let owner2 = $state("");
  let show = $state(false);
  let perms = $state<PdfPermissions>({
    print: true,
    printHigh: true,
    copy: true,
    annotate: true,
    fill: true,
    modify: true,
    assemble: true,
  });
  let first: HTMLInputElement | undefined = $state();
  let userField: HTMLInputElement | undefined = $state();
  $effect(() => void tick().then(() => (untrack(() => mode) === "new" ? userField : first)?.focus()));
  // Bloqueio do app (R24): as senhas digitadas e não confirmadas somem.
  $effect(() => {
    void passwordAsk.wipe;
    untrack(() => {
      user = "";
      user2 = "";
      ownerPw = "";
      owner2 = "";
      show = false;
    });
  });

  const PERMS: { key: keyof PdfPermissions; label: string }[] = [
    { key: "print", label: tk("Imprimir") },
    { key: "printHigh", label: tk("Imprimir em alta qualidade") },
    { key: "copy", label: tk("Copiar o texto") },
    { key: "annotate", label: tk("Anotar e preencher") },
    { key: "modify", label: tk("Alterar o conteúdo") },
    { key: "assemble", label: tk("Montar páginas") },
  ];
  const restricted = $derived(Object.values(perms).some((v) => !v));
  const problem = $derived.by((): string => {
    if (mode === "none" && protection && !confirmNone) return t("Confirme que a cópia vai sem senha.");
    if (mode !== "new") return "";
    if (!user && !ownerPw) return t("Digite ao menos uma senha.");
    if (user !== user2) return t("As duas senhas de abertura não são iguais.");
    if (ownerPw !== owner2) return t("As duas senhas de dono não são iguais.");
    if (restricted && (!ownerPw || ownerPw === user)) {
      return t("Para restringir permissões, a senha de dono é obrigatória e diferente da de abertura.");
    }
    return "";
  });
  const short = $derived(mode === "new" && [user, ownerPw].some((p) => p.length > 0 && p.length < 8));

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (problem) return;
    if (mode === "keep") onconfirm(canUpgrade && upgrade ? { mode: "upgrade" } : { mode: "keep" });
    else if (mode === "none") onconfirm({ mode: "none" });
    else onconfirm({ mode: "new", user, owner: ownerPw, permissions: { ...perms, fill: perms.annotate || perms.fill } });
  }
</script>

<Modal onclose={oncancel} label={title} width={480}>
  <form class="protect" onsubmit={submit}>
    <h2>{title}</h2>
    <fieldset>
      <legend>{t("Proteção da cópia")}</legend>
      {#if fromProtected}
        <p class="warn">{t("Algum dos PDFs juntados era protegido por senha. Sem proteção, a cópia abre para qualquer pessoa.")}</p>
      {/if}
      {#if protection}
        <label class="opt">
          <input type="radio" name="protect" value="keep" bind:group={mode} bind:this={first} />
          <span>
            {t("Manter a proteção do original")}
            <small>{algorithmName(protection.algorithm)}</small>
          </span>
        </label>
        {#if mode === "keep" && canUpgrade}
          <label class="sub">
            <input type="checkbox" bind:checked={upgrade} />
            <span>{t("Atualizar para AES-256 (as mesmas senhas)")}</span>
          </label>
        {:else if mode === "keep" && upgradeBlocked}
          <p class="sub note">
            {upgradeBlocked === "samePassword"
              ? t("Não dá para atualizar para AES-256: a senha de dono é igual à de abertura e há restrições. A proteção fica como está.")
              : t("Não dá para atualizar para AES-256 sem mudar a senha de abertura (ela tem caracteres que o AES-256 grava de outro jeito). A proteção fica como está.")}
          </p>
        {/if}
      {/if}
      <label class="opt" title={owner ? undefined : t("Só com a senha de dono (Desbloquear permissões…).")}>
        {#if protection}
          <input type="radio" name="protect" value="none" bind:group={mode} disabled={!owner} />
        {:else}
          <input type="radio" name="protect" value="none" bind:group={mode} bind:this={first} />
        {/if}
        <span>
          {t("Sem proteção")}
          {#if !owner}<small>{t("Só com a senha de dono (Desbloquear permissões…).")}</small>{/if}
        </span>
      </label>
      {#if mode === "none" && protection}
        <label class="sub">
          <input type="checkbox" bind:checked={confirmNone} />
          <span>{t("Entendo que a cópia vai abrir sem senha, para qualquer pessoa.")}</span>
        </label>
      {/if}
      <label class="opt">
        <input type="radio" name="protect" value="new" bind:group={mode} disabled={!owner} />
        <span>
          {t("Proteger com senha…")}
          {#if !owner}<small>{t("Só com a senha de dono (Desbloquear permissões…).")}</small>{/if}
        </span>
      </label>
    </fieldset>

    {#if mode === "new"}
      <div class="grid">
        <label for="p-user">{t("Senha para abrir (opcional)")}</label>
        <input id="p-user" bind:this={userField} type={show ? "text" : "password"} bind:value={user} maxlength="127" autocomplete="new-password" />
        <label for="p-user2">{t("Repita a senha para abrir")}</label>
        <input id="p-user2" type={show ? "text" : "password"} bind:value={user2} maxlength="127" autocomplete="new-password" />
        <label for="p-owner">{t("Senha de dono (permissões)")}</label>
        <input id="p-owner" type={show ? "text" : "password"} bind:value={ownerPw} maxlength="127" autocomplete="new-password" />
        <label for="p-owner2">{t("Repita a senha de dono")}</label>
        <input id="p-owner2" type={show ? "text" : "password"} bind:value={owner2} maxlength="127" autocomplete="new-password" />
      </div>
      <label class="sub">
        <input type="checkbox" bind:checked={show} />
        <span>{t("Mostrar as senhas")}</span>
      </label>
      <fieldset>
        <legend>{t("Quem abrir com a senha de abertura pode")}</legend>
        <div class="perms">
          {#each PERMS as p (p.key)}
            <label class="sub">
              <input type="checkbox" bind:checked={perms[p.key]} disabled={p.key === "printHigh" && !perms.print} />
              <span>{t(p.label)}</span>
            </label>
          {/each}
        </div>
      </fieldset>
      <p class="note">{t("Gravado com AES-256. A senha não pode ser recuperada se for esquecida.")}</p>
      {#if short}<p class="note">{t("Senha com menos de 8 caracteres é fácil de adivinhar.")}</p>{/if}
    {/if}
    {#if signed && (mode !== "keep" || (canUpgrade && upgrade))}
      <p class="warn">{t("A cópia será regravada por inteiro: a assinatura digital deixa de valer nela.")}</p>
    {/if}
    {#if problem && (mode === "new" ? user || user2 || ownerPw || owner2 : mode === "none")}
      <p class="error" role="alert">{problem}</p>
    {/if}
    <div class="foot">
      <button type="button" class="text" onclick={oncancel}>{t("Cancelar")}</button>
      <button type="submit" class="text primary" data-action="protect-ok" disabled={!!problem}>{t("Continuar")}</button>
    </div>
  </form>
</Modal>

<style>
  .protect {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  h2 {
    margin: 0;
    font-size: 16px;
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  legend {
    font-weight: 600;
    margin-bottom: 4px;
  }
  .opt,
  .sub {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }
  .sub {
    margin-left: 22px;
  }
  .opt span,
  .sub span {
    display: flex;
    flex-direction: column;
  }
  small {
    color: var(--text-muted);
  }
  .grid {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 10px;
    align-items: center;
  }
  @media (max-width: 480px) {
    .grid {
      grid-template-columns: 1fr;
    }
  }
  .grid input {
    min-width: 0;
    padding: 5px 9px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .perms {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: 4px;
  }
  .perms .sub {
    margin-left: 0;
  }
  .note {
    margin: 0;
    color: var(--text-muted);
  }
  .warn {
    margin: 0;
    color: var(--warn-text);
  }
  .error {
    margin: 0;
    color: var(--danger);
  }
  .foot {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  button.text {
    padding: 6px 12px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  button.primary {
    background: var(--primary);
    color: var(--primary-text);
  }
  button:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
