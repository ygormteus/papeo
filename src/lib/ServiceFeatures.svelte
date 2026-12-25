<script lang="ts">
  import { t } from "./i18n.svelte";
  import type { ServiceKind } from "./api";
  let { kind, reader, pilot }: { kind: ServiceKind; reader: boolean; pilot: boolean } = $props();
  const chat = $derived(["whatsapp", "telegram", "nextcloud"].includes(kind));
  const mail = $derived(["gmail", "outlook", "email"].includes(kind));
  const rows = $derived([
    [t("Mensagens"), reader ? t("Leitor do Papeo") : pilot ? t("Site em teste") : t("Site")],
    [t("Contador"), reader ? t("Sim") : t("Depende do site")],
    [t("Avisos em segundo plano"), reader ? t("Com conexão") : t("Se o site estiver ativo e avisar")],
    [
      t("Resposta pela notificação"),
      chat && (kind !== "nextcloud" || reader) ? t("Quando disponível") : t("Não"),
    ],
    [
      t("Busca nas mensagens"),
      reader ? (mail ? t("Lista local e servidor") : t("Histórico disponível")) : t("No próprio site"),
    ],
    [t("Sem a página aberta"), reader ? t("Sim") : t("Não")],
  ]);
</script>

<details>
  <summary>{t("Recursos desta conta")}</summary>
  <dl>
    {#each rows as row (row[0])}<dt>{row[0]}</dt>
      <dd>{row[1]}</dd>{/each}
  </dl>
</details>

<style>
  details {
    padding: 10px 12px;
    border-radius: 9px;
    background: var(--bg-subtle);
    font-size: 12px;
  }
  summary {
    cursor: pointer;
    font-weight: 600;
  }
  dl {
    margin: 12px 0 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 8px 12px;
  }
  dd {
    margin: 0;
    color: var(--text-muted);
    text-align: right;
  }
</style>
