<script lang="ts">
  import { t } from "../i18n.svelte";
  import { ABOUT, api, type Snapshot } from "../api";
  import type { Run } from "./types";
  import { Bug, CodeXml, Info, UserRound } from "@lucide/svelte";

  let { snap, run }: { snap: Snapshot; run: Run } = $props();
  const settings = $derived(snap.settings);
</script>

<section class="card sset about" aria-labelledby="s-about">
  <h2 id="s-about"><Info size={18} /> {t("Sobre")}</h2>
  <div class="about-head">
    <img src="/favicon.svg" alt="" width="56" height="56" />
    <div class="text">
      <span class="about-name">Papeo</span>
      <span class="hint">{t("Versão {versao}", { versao: snap.appVersion })}</span>
      <span class="hint">
        {t("Feito por")}
        <button class="link" onclick={() => run(api.openUrl(ABOUT.profile))}>{ABOUT.author}</button>
      </span>
    </div>
  </div>
  <div class="choices about-links">
    <button class="btn" onclick={() => run(api.openUrl(ABOUT.profile))}>
      <UserRound size={16} /> {t("Perfil no GitHub")}
    </button>
    <button class="btn" onclick={() => run(api.openUrl(ABOUT.repo))}>
      <CodeXml size={16} /> {t("Código-fonte")}
    </button>
    <button class="btn" onclick={() => run(api.openUrl(ABOUT.issues))}>
      <Bug size={16} /> {t("Relatar um problema")}
    </button>
  </div>
  <p class="hint about-license">
    {t("Software livre e gratuito, sob a licença GPL-3.0. Sem propaganda e sem coleta de dados.")}
  </p>
  <p class="hint about-license">
    {t("Inclui o RNNoise (© Xiph.Org, Mozilla, Jean-Marc Valin e outros; licença BSD-3-Clause), compilado pelo Jitsi (Apache-2.0), na limpeza das mensagens de voz.")}
  </p>
</section>

<style>
  .about-head {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 14px 0;
    border-top: 1px solid var(--border);
  }

  .about-head img {
    border-radius: 13px;
    flex: none;
  }

  .about-name {
    font-size: 18px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }

  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--text);
    font: inherit;
    font-weight: 500;
    text-decoration: underline;
    text-underline-offset: 2px;
    cursor: pointer;
  }

  .about-links {
    flex-wrap: wrap;
  }

  .about-license {
    margin: 14px 0 16px;
  }
</style>
