<script lang="ts">
  // Meu perfil (spec 52, R53): foto, nome, recado e número.
  import { LoaderCircle, Camera, Trash2 } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { t } from "../i18n.svelte";
  import type { WaProfile, WaProfileChange } from "../api";
  import { squareJpeg } from "./photo";

  let {
    profile,
    loading,
    error,
    busy,
    onsave,
    onphoto,
    onclose,
  }: {
    profile: WaProfile | null;
    loading: boolean;
    error: string;
    busy: boolean;
    onsave: (change: WaProfileChange) => void;
    onphoto: (jpeg: Uint8Array) => void;
    onclose: () => void;
  } = $props();

  const serverName = $derived(profile?.name ?? "");
  const serverAbout = $derived(profile?.about ?? "");

  let name = $state("");
  let about = $state("");
  let confirmRemove = $state(false);
  let photoError = $state("");
  let fileInput = $state<HTMLInputElement>();

  // Os campos acompanham o que o WhatsApp devolve (ao abrir e depois de salvar).
  $effect(() => {
    name = serverName;
  });
  $effect(() => {
    about = serverAbout;
  });

  const nameChanged = $derived(name.trim() !== "" && name.trim() !== serverName.trim());
  const aboutChanged = $derived(about.trim() !== serverAbout.trim());

  function initials(text: string) {
    const parts = text
      .replace(/[^\p{L}\p{N}\s]/gu, "")
      .trim()
      .split(/\s+/)
      .filter(Boolean);
    return ((parts[0]?.[0] ?? "") + (parts.length > 1 ? (parts.at(-1)?.[0] ?? "") : "")).toUpperCase() || "#";
  }

  async function picked(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    photoError = "";
    try {
      onphoto(await squareJpeg(file));
    } catch (err) {
      photoError = String(err);
    }
  }

  function removePhoto() {
    confirmRemove = false;
    onsave({ op: "removePhoto" });
  }

  function onkey(e: KeyboardEvent) {
    // Esc dentro da confirmação só a desfaz.
    if (e.key === "Escape" && confirmRemove) {
      e.preventDefault();
      e.stopPropagation();
      confirmRemove = false;
    }
  }
</script>

<Modal onclose={() => !busy && onclose()} label={t("Meu perfil")} width={400}>
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="profile" role="group" aria-label={t("Meu perfil")} onkeydown={onkey}>
    <h2>{t("Meu perfil")}</h2>

    {#if loading && !profile}
      <p class="state"><LoaderCircle size={18} class="spin" /></p>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}

    {#if profile}
      <section class="photo">
        <span class="avatar">
          {#if profile.photo}<img src={profile.photo} alt="" />{:else}{initials(profile.name)}{/if}
        </span>
        {#if confirmRemove}
          <div class="confirm" role="group" aria-label={t("Tirar a foto do perfil?")}>
            <span>{t("Tirar a foto do perfil?")}</span>
            <div class="row">
              <button type="button" class="btn small" onclick={() => (confirmRemove = false)}>{t("Cancelar")}</button>
              <button type="button" class="btn small btn-danger" disabled={busy} onclick={removePhoto}>{t("Tirar")}</button>
            </div>
          </div>
        {:else}
          <div class="row">
            <button type="button" class="btn small" disabled={busy} onclick={() => fileInput?.click()}>
              <Camera size={14} />{t("Trocar a foto")}
            </button>
            {#if profile.photo}
              <button type="button" class="btn small" disabled={busy} onclick={() => (confirmRemove = true)}>
                <Trash2 size={14} />{t("Tirar a foto")}
              </button>
            {/if}
          </div>
        {/if}
        <input bind:this={fileInput} class="hidden" type="file" accept="image/jpeg,image/png,image/webp" tabindex="-1" onchange={picked} />
        {#if photoError}<p class="error" role="alert">{photoError}</p>{/if}
      </section>

      <form
        class="block"
        onsubmit={(e) => {
          e.preventDefault();
          if (nameChanged && !busy) onsave({ op: "name", text: name.trim() });
        }}
      >
        <label class="lbl" for="profile-name">{t("Nome")}</label>
        <div class="line">
          <input id="profile-name" class="inp" type="text" bind:value={name} maxlength={25} autocomplete="off" />
          <button type="submit" class="btn small btn-primary" disabled={busy || !nameChanged}>{t("Salvar")}</button>
        </div>
        <p class="muted">{t("Aparece para quem não tem você nos contatos.")}</p>
      </form>

      <form
        class="block"
        onsubmit={(e) => {
          e.preventDefault();
          if (aboutChanged && !busy) onsave({ op: "about", text: about.trim() });
        }}
      >
        <label class="lbl" for="profile-about">{t("Recado")}</label>
        <div class="line top">
          <textarea id="profile-about" class="inp" rows="2" bind:value={about} maxlength={139}></textarea>
          <button type="submit" class="btn small btn-primary" disabled={busy || !aboutChanged}>{t("Salvar")}</button>
        </div>
      </form>

      {#if profile.phone}
        <div class="block">
          <span class="lbl">{t("Número")}</span>
          <span class="phone">{profile.phone}</span>
        </div>
      {/if}
    {/if}

    <div class="dialog-actions">
      <button type="button" class="btn" onclick={onclose} disabled={busy}>{t("Fechar")}</button>
    </div>
  </div>
</Modal>

<style>
  .profile h2 {
    margin: 0 0 10px;
    font-size: 17px;
  }
  .state {
    display: flex;
    justify-content: center;
    margin: 12px 0;
    color: var(--text-muted);
  }
  .photo {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    margin-bottom: 8px;
  }
  .avatar {
    display: grid;
    place-items: center;
    width: 112px;
    height: 112px;
    overflow: hidden;
    border-radius: 50%;
    background: var(--bg-hover);
    color: var(--text-muted);
    font-size: 34px;
    font-weight: 600;
  }
  .avatar img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 6px;
  }
  .confirm {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }
  .hidden {
    display: none;
  }
  .block {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 12px;
  }
  .lbl {
    font-size: 13px;
    font-weight: 500;
  }
  .line {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .line.top {
    align-items: flex-start;
  }
  .inp {
    flex: 1;
    min-width: 0;
    box-sizing: border-box;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    outline: none;
  }
  textarea.inp {
    resize: vertical;
    min-height: 52px;
  }
  .inp:focus {
    border-color: var(--primary);
  }
  .muted {
    margin: 0;
    font-size: 12px;
    color: var(--text-muted);
  }
  .phone {
    font-size: 14px;
    user-select: text;
    -webkit-user-select: text;
  }
  .error {
    margin: 8px 0 0;
    font-size: 13px;
    color: var(--danger);
  }
  .btn.small {
    height: 32px;
    padding: 0 10px;
    font-size: 13px;
    gap: 6px;
    flex-shrink: 0;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .dialog-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 16px;
  }
  .profile :global(.spin) {
    animation: profile-spin 1s linear infinite;
  }
  @keyframes profile-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
