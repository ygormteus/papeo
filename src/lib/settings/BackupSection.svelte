<script lang="ts">
  import { t } from "../i18n.svelte";
  import { api, errorMessage } from "../api";
  import { Download, Upload } from "@lucide/svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { dateKey } from "../tasks";

  let {
    message,
    onmessage,
    onrestore,
  }: {
    message: string;
    onmessage: (message: string) => void;
    onrestore: (path: string, preview: { services: string[]; tasks?: number | null; notes?: number | null }) => void;
  } = $props();

  async function exportBackup() {
    onmessage("");
    try {
      // Data local (o ISO é UTC: à noite no Brasil já seria amanhã).
      const date = dateKey(new Date());
      const path = await save({
        title: t("Exportar configuração"),
        defaultPath: `papeo-backup-${date}.json`,
        filters: [{ name: t("Backup do Papeo"), extensions: ["json"] }],
      });
      if (!path) return;
      await api.exportConfig(path);
      onmessage(t("Configuração exportada."));
    } catch (err) {
      onmessage(errorMessage(err));
    }
  }

  async function importBackup() {
    onmessage("");
    try {
      const path = await open({
        title: t("Importar configuração"),
        filters: [{ name: t("Backup do Papeo"), extensions: ["json"] }],
      });
      if (typeof path !== "string") return;
      const preview = await api.previewBackup(path);
      onrestore(path, preview);
    } catch (err) {
      onmessage(errorMessage(err));
    }
  }
</script>

<section class="card sset" aria-labelledby="s-backup">
  <h2 id="s-backup"><Download size={18} /> {t("Backup")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Exportar ou restaurar a configuração")}</span>
      <span class="hint">
        {t("Serviços, nomes, cores, ordem, preferências, tarefas e anotações (o arquivo não é criptografado: guarde em lugar seguro). Conversas e logins não entram: em outro computador, cada serviço pede login de novo.")}
      </span>
    </div>
    <div class="choices">
      <button class="btn" onclick={exportBackup}><Upload size={16} /> {t("Exportar…")}</button>
      <button class="btn" onclick={importBackup}><Download size={16} /> {t("Importar…")}</button>
    </div>
  </div>
  {#if message}<p class="message" role="status">{message}</p>{/if}
</section>
