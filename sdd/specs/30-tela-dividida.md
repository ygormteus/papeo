# 30 — Tela dividida

- **Estado:** implementada
- **Versão:** 0.17.0
- **Relacionadas:** 01 (contas), 02 (não lidas), 09/29 (leitores), 12
  (hibernação)
- **Estendida pela 44:** linhas (um sobre o outro), até 3 painéis e
  proporções em `papeo.splitLayout`; o `Split {left, right, ratio}`
  descrito aqui virou `{dir, panes, ratios}` (R1 desta spec continua
  valendo como o caso de 2 colunas).

## Problema

Quem atende por duas contas ao mesmo tempo (dois WhatsApp, dois e-mails,
WhatsApp e e-mail) precisa alternar na barra lateral a cada mensagem.

## Fora do escopo

- Três ou mais painéis; divisão em cima e embaixo.
- A mesma conta nos dois lados (o WhatsApp Web só aceita uma sessão).
- Guardar a divisão entre aberturas do app (só a proporção fica guardada).

## Requisitos

- **R1.** Há três jeitos de dividir a tela, todos com WhatsApp, e-mail ou
  qualquer outra conta:
  - arrastar uma conta da barra lateral para o conteúdo: aparecem as áreas
    "Abrir à esquerda" e "Abrir à direita" (sem conta aberta, "Abrir
    aqui"); soltar numa metade já dividida troca a conta dela;
  - botão "Dividir a tela" na barra de cima, com a lista das outras contas;
  - menu da conta: "Abrir em tela dividida" (outra conta) ou "Dividir a
    tela com…" (a aberta, ou sem nenhuma aberta).
  A conta escolhida fica em foco.
- **R2.** As duas contas ficam visíveis lado a lado, cada uma com o site ou
  com o leitor do Papeo (e-mail, Talk). Um divisor arrastável muda a
  proporção (entre 25% e 75%); a proporção fica guardada neste computador.
- **R3.** Uma das metades está em foco: a barra superior (zoom, recarregar,
  hibernar, site/leitor) e os atalhos do leitor agem nela. Clicar numa
  metade a põe em foco; a barra lateral marca as duas, a em foco mais forte.
- **R4.** Escolher outra conta na barra lateral troca a conta da metade em
  foco; escolher uma das duas só muda o foco. Ir para o Início, ou
  remover, hibernar ou apagar os dados de uma das duas, fecha a divisão.
- **R5.** "Fechar divisão" (barra superior) volta a uma conta só, a em
  foco.
- **R6.** As duas contas contam como "na tela": sem aviso da conversa aberta
  em nenhuma delas, sem hibernar, e o alarme de "não responde" vale para
  as duas.
- **R7.** Sem divisão, nada muda (nenhum custo de memória ou consulta).
- **R8.** Conta à vista fora do modo atual (a outra metade da tela
  dividida ou uma janela separada) continua na barra lateral, como a
  aberta; os vizinhos de "Mover para cima/baixo" seguem a mesma lista.
  O fim do arraste do divisor não troca o estado por um mais antigo.

## Design

- **Estado** (`state.rs`, só na memória): `Inner.split: Option<Split>`
  (`left`, `right`, `ratio`). `active` continua sendo a conta em foco e é
  sempre uma das duas. `Inner::on_screen(id)` substitui as comparações com
  `active` que significam "visível"; `Inner::pane_area(id)` dá o retângulo
  de cada metade (área do conteúdo dividida pela proporção, com divisor de
  `SPLIT_GAP` px). O `Snapshot` ganha `split: {left, right, ratio} | null`.
- **Comandos:** `split_open(id, ratio, left?)`, `split_close()`,
  `split_ratio(ratio)` (capability `default`; `api.ts`, `devMock.ts`).
  `activate` troca a metade em foco quando a conta não é uma das duas.
- **Foco por clique no site:** o shim avisa `service_status` com
  `focus: true` quando a página ganha foco; com divisão, a conta vira a em
  foco (sem publicar se já era).
- **Arrastar:** por eventos de ponteiro (`Sidebar.svelte`, ponteiro preso ao
  item depois de 5 px), não pelo arraste do HTML: no macOS o arraste nativo
  prende a thread principal até soltar, então a webview do site (nativa, por
  cima da interface) só sumia depois do soltar e as áreas não recebiam o
  cursor (0.18.0). O lado vem de `elementFromPoint` sobre `[data-drop-side]`;
  a mesma lógica reordena quando o ponteiro está sobre a barra lateral.
- **Interface:** `App.svelte` desenha as metades com o mesmo cálculo do
  backend (leitores dentro delas) e o divisor; `MailReader` recebe
  `focused` para os atalhos; `Sidebar` marca a conta da outra metade;
  `Topbar` ganha "Fechar divisão".
- **Concorrência:** nada novo; criar a webview segue fora do lock.
- **Peso:** a outra conta já costuma estar carregada; a divisão só deixa as
  duas visíveis (sem desaceleração de timers na metade de trás).

## Tarefas

1. [x] Estado, retângulos e comandos.
2. [x] Usos de `active` como "visível" passam por `on_screen`.
3. [x] Interface: metades, divisor, foco, menu, barra.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R2 | teste `split_panes_divide_the_area` | não verificado (app) | — |
| R1, R3–R6 | não verificado no app (0.17.0: o menu só aparecia em conta diferente da aberta; 0.17.1 acrescenta arrastar e o botão da barra) | — | — |
| R8 | `api.inSidebar` (`Sidebar.svelte`, `App.menuItems`); `dragDivider` com `fresher`; navegador comum (mock) — ver handoff | não verificado (app) | — |
| R1 (arrastar) | navegador comum (mock, Playwright): áreas aparecem, o lado sob o cursor acende, soltar divide; reordenar, clique e Esc seguem funcionando | não verificado (app) | — |
| Concorrência, R7 | revisão crítica independente: sem deadlock nem estado inconsistente; corrigidos o aviso de foco tratado como sinal de vida (agora só muda o foco), a metade de trás em branco ao tirar o IMAP, o leitor recarregando ao dividir/fechar, "apagar dados" na metade em foco e o arraste com moldura | — | — |
