<script lang="ts">
  import { t } from "../i18n.svelte";
  import { RELOAD_OPTIONS, api, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { MemoryStick, Power } from "@lucide/svelte";
  import Switch from "../Switch.svelte";
  import { home, setConfirmFree } from "../homeState.svelte";

  let { snap, run }: { snap: Snapshot; run: Run } = $props();
  const settings = $derived(snap.settings);
</script>

<section class="card sset" aria-labelledby="s-system">
  <h2 id="s-system"><Power size={18} /> {t("Inicialização e janela")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Abrir com o sistema")}</span>
      <span class="hint">{t("O Papeo inicia junto com o computador.")}</span>
    </div>
    <Switch checked={snap.autostart} label={t("Abrir com o sistema")} onchange={(v) => run(api.setAutostart(v))} />
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Começar escondido na bandeja")}</span>
      <span class="hint">{t("Quando aberto com o sistema, fica só no ícone da bandeja/menu bar.")}</span>
    </div>
    <Switch
      checked={settings.startHidden}
      label={t("Começar escondido")}
      disabled={!snap.autostart}
      onchange={(v) => run(api.setPreferences({ startHidden: v }))}
    />
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Fechar a janela mantém o Papeo na bandeja")}</span>
      <span class="hint">{t("As notificações continuam chegando. Para sair, use o ícone da bandeja → Sair.")}</span>
    </div>
    <Switch
      checked={settings.closeToTray}
      label={t("Manter na bandeja ao fechar")}
      onchange={(v) => run(api.setPreferences({ closeToTray: v }))}
    />
  </div>
</section>

<section class="card sset" aria-labelledby="s-memory">
  <h2 id="s-memory"><MemoryStick size={18} /> {t("Memória")}</h2>
  <div class="row">
    <div class="text">
      <span class="label">{t("Recarregar serviço pesado")}</span>
      <span class="hint">
        {t("Sites como o WhatsApp Web acumulam memória com o tempo. Recarrega o serviço quando ele passa do limite, só em segundo plano e parado há 10 min, no máximo uma vez por hora. Com o computador sem uso há 20 min, o limite cai para a metade (mínimo 1 GB), para tudo estar leve quando você voltar. Nunca durante chamadas, áudio ou vídeo. As notificações continuam.")}
      </span>
    </div>
    <select
      class="select"
      aria-label={t("Recarregar serviço pesado")}
      value={settings.reloadAboveMb}
      onchange={(e) => run(api.setPreferences({ reloadAboveMb: Number(e.currentTarget.value) }))}
    >
      {#each RELOAD_OPTIONS as option (option.mb)}
        <option value={option.mb}>{t(option.label)}</option>
      {/each}
    </select>
  </div>

  <div class="row">
    <div class="text">
      <span class="label">{t("Confirmar antes de liberar memória")}</span>
      <span class="hint">{t("Ao clicar no indicador de memória no topo, pergunta antes de recarregar as contas.")}</span>
    </div>
    <Switch
      checked={home.confirmFree}
      label={t("Confirmar antes de liberar memória")}
      onchange={setConfirmFree}
    />
  </div>
</section>
