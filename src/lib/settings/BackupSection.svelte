<script lang="ts">
  import { onMount } from "svelte";
  import { locale, t } from "../i18n.svelte";
  import { api, errorMessage, onAutoBackup, type AutoBackup } from "../api";
  import { CalendarClock, Download, Upload } from "@lucide/svelte";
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

  // ---- Backup automático (spec 76)

  let auto = $state<AutoBackup | null>(null);
  let autoBusy = $state(false);
  let autoError = $state("");
  async function autoRun(run: () => Promise<AutoBackup>) {
    if (autoBusy) return;
    autoBusy = true;
    autoError = "";
    try {
      auto = await run();
    } catch (err) {
      autoError = errorMessage(err);
      // A pasta pode ter mudado mesmo com o erro da cópia.
      auto = await api.autoBackupState().catch(() => auto);
    } finally {
      autoBusy = false;
    }
  }
  async function chooseDir() {
    try {
      const dir = await open({ title: t("Pasta do backup automático"), directory: true });
      if (typeof dir === "string") await autoRun(() => api.autoBackupSet(dir));
    } catch (err) {
      autoError = errorMessage(err);
    }
  }
  onMount(() => {
    void autoRun(api.autoBackupState);
    const off = onAutoBackup(() => {
      // A cópia pedida aqui já devolve o estado.
      if (!autoBusy) void autoRun(api.autoBackupState);
    });
    return () => void off.then((stop) => stop());
  });
  const when = (secs: number) => new Date(secs * 1000).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" });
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
  <div class="row" aria-busy={autoBusy}>
    <div class="text">
      <span class="label"><CalendarClock size={15} /> {t("Backup automático")}</span>
      <span class="hint">
        {t("Uma cópia por semana, com o Papeo aberto, na pasta que você escolher. Ficam as 8 mais novas deste computador. O arquivo não é criptografado.")}
      </span>
      {#if auto?.dir}
        <span class="hint dir">{auto.dir}</span>
        <span class="hint" role="status">{autoBusy ? t("Gravando a cópia…") : auto.last ? t("Última cópia: {quando}.", { quando: when(auto.last) }) : t("Nenhuma cópia ainda.")}</span>
      {/if}
      {#if autoError || auto?.error}<span class="problem" role="alert">{autoError || t("A última cópia falhou: {erro}", { erro: auto?.error ?? "" })}</span>{/if}
    </div>
    <div class="choices">
      {#if auto?.dir}
        <button class="btn" disabled={autoBusy} onclick={() => autoRun(api.autoBackupNow)}>{t("Fazer agora")}</button>
        <button class="btn" disabled={autoBusy} onclick={chooseDir}>{t("Trocar pasta…")}</button>
        <button class="btn" disabled={autoBusy} onclick={() => autoRun(() => api.autoBackupSet(null))}>{t("Desligar")}</button>
      {:else}
        <button class="btn" disabled={autoBusy} onclick={chooseDir}>{t("Escolher pasta…")}</button>
      {/if}
    </div>
  </div>
  {#if message}<p class="message" role="status">{message}</p>{/if}
</section>

<style>
  /* Três botões não espremem o texto: descem quando falta largura. */
  .row {
    flex-wrap: wrap;
  }
  .row .text {
    flex: 1 1 260px;
  }
  .label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .dir {
    overflow-wrap: anywhere;
  }
  .problem {
    font-size: 13px;
    color: var(--danger);
  }
</style>
