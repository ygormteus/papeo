<script lang="ts">
  import Modal from "./Modal.svelte";
  import { t } from "./i18n.svelte";

  // Escolha das atualizações (spec 10, R1, R8 e R9): na primeira abertura
  // (`first`), as três opções; para quem já usava o Papeo, só a pergunta da
  // instalação sozinha. Esc e clique fora mantêm "só avisar".
  let {
    first,
    onchoose,
  }: {
    first: boolean;
    onchoose: (check: boolean, auto: boolean) => void;
  } = $props();
</script>

<Modal onclose={() => onchoose(true, false)} label={first ? t("Atualizações do Papeo") : t("Atualizar sozinho?")} width={460}>
  <h2>{first ? t("Atualizações do Papeo") : t("Atualizar sozinho?")}</h2>
  {#if first}
    <p>
      {t("A cada 2 horas, o Papeo consulta o GitHub para saber se há versão nova. O GitHub vê o seu endereço IP; nada mais é enviado.")}
    </p>
  {/if}
  <p>
    {t("Com \"Atualizar sozinho\", a versão nova é baixada e instalada sem você clicar: um dia depois de aparecer e só com o computador parado, sem chamada e sem nada por enviar ou salvar. O Papeo reabre em seguida.")}
  </p>
  <p class="small">{t("Dá para mudar em Configurações → Sistema.")}</p>
  <div class="actions">
    {#if first}
      <button class="btn off" onclick={() => onchoose(false, false)}>{t("Não verificar")}</button>
    {/if}
    <!-- svelte-ignore a11y_autofocus -->
    <button class="btn" onclick={() => onchoose(true, false)} autofocus>{first ? t("Só avisar") : t("Continuar só avisando")}</button>
    <button class="btn btn-primary" onclick={() => onchoose(true, true)}>{t("Atualizar sozinho")}</button>
  </div>
</Modal>

<style>
  h2 {
    margin: 0 0 8px;
    font-size: 18px;
    font-weight: 600;
  }
  p {
    margin: 0 0 12px;
    color: var(--text-muted);
  }
  .small {
    font-size: 12.5px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 16px;
  }
  .off {
    margin-right: auto;
  }
</style>
