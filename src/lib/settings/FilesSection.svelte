<script lang="ts">
  import { t } from "../i18n.svelte";
  import { ATTACHMENT_OPTIONS, LINK_OPTIONS, api, errorMessage, isMac, type AttachmentMode, type LinkTarget, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { FileText, FolderOpen, HardDrive, Link } from "@lucide/svelte";
  import { open } from "@tauri-apps/plugin-dialog";

  let {
    snap,
    run,
    onerror,
  }: {
    snap: Snapshot;
    run: Run;
    /** Erro ao escolher a pasta: aparece na mensagem de Backup (comportamento original). */
    onerror: (message: string) => void;
  } = $props();
  const settings = $derived(snap.settings);

  async function chooseDownloads() {
    try {
      const dir = await open({ directory: true, title: t("Pasta dos downloads") });
      if (typeof dir === "string") await run(api.setDownloadsDir(dir));
    } catch (err) {
      onerror(errorMessage(err));
    }
  }
</script>

<section class="card sset" aria-labelledby="s-links">
  <h2 id="s-links"><Link size={18} /> {t("Links e anexos")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Abrir links")}</span>
      <span class="hint">
        {t("Na prévia, o link abre numa janela pequena sobre o Papeo, sem login e sem guardar nada. Fechar a prévia libera a memória; \"Abrir no navegador\" continua de onde parou.")}
      </span>
    </div>
    <select
      class="select"
      aria-label={t("Abrir links")}
      value={settings.openLinks}
      onchange={(e) => run(api.setPreferences({ openLinks: e.currentTarget.value as LinkTarget }))}
    >
      {#each LINK_OPTIONS as option (option.value)}
        <option value={option.value}>{t(option.label)}</option>
      {/each}
    </select>
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Anexos")}</span>
      <span class="hint">
        {t("Ao visualizar antes, planilhas, PDFs, documentos e imagens abrem numa janela do Papeo antes de ir para a pasta de downloads; de lá, salve ou abra no app (Excel, Word…) para editar. Outros arquivos são salvos direto.")}
        {#if !isMac}{t("No Windows, Excel e Word abrem pelo próprio app.")}{/if}
      </span>
    </div>
    <select
      class="select"
      aria-label={t("Anexos")}
      value={settings.attachments}
      onchange={(e) => run(api.setPreferences({ attachments: e.currentTarget.value as AttachmentMode }))}
    >
      {#each ATTACHMENT_OPTIONS as option (option.value)}
        <option value={option.value}>{t(option.label)}</option>
      {/each}
    </select>
  </div>
</section>

<section class="card sset" aria-labelledby="s-dl">
  <h2 id="s-dl"><HardDrive size={18} /> {t("Downloads")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Pasta dos arquivos baixados")}</span>
      <span class="hint path" title={snap.downloadsDir}>{snap.downloadsDir}</span>
    </div>
    <div class="choices">
      <button class="btn" onclick={() => run(api.openDownloadsDir())}><FolderOpen size={16} /> {t("Abrir")}</button>
      <button class="btn" onclick={chooseDownloads}>{t("Alterar…")}</button>
      {#if settings.downloadsDir}
        <button class="btn" onclick={() => run(api.setDownloadsDir(null))}>{t("Usar padrão")}</button>
      {/if}
    </div>
  </div>
</section>

<section class="card sset" aria-labelledby="s-docs">
  <h2 id="s-docs"><FileText size={18} /> {t("Documentos")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Autor das anotações")}</span>
      <span class="hint">
        {t("Nome gravado nas anotações que você faz em PDFs. Em branco, as anotações ficam sem autor.")}
      </span>
    </div>
    <input
      class="input author"
      type="text"
      maxlength="100"
      autocomplete="off"
      aria-label={t("Autor das anotações")}
      placeholder={t("Sem autor")}
      value={settings.annotationAuthor ?? ""}
      onchange={(e) => run(api.setPreferences({ annotationAuthor: e.currentTarget.value }))}
    />
  </div>
</section>

<style>
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    user-select: text;
    -webkit-user-select: text;
  }

  .author {
    height: 34px;
    width: min(240px, 100%);
  }
</style>
