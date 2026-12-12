# 32 — Conta em janela separada

- **Estado:** implementada
- **Versão:** 0.18.0
- **Relacionadas:** 30 (tela dividida), 05 (bloqueio), 09/29 (leitores),
  12 (hibernação)

## Problema

Quem usa dois monitores, ou quer o WhatsApp de um lado e o e-mail do outro
em janelas que se movem à parte, só tem a janela principal (e a tela
dividida dentro dela).

## Fora do escopo

- Lembrar as janelas separadas entre aberturas do app (cada uma volta para
  a janela principal ao fechar o Papeo).
- Barra superior (zoom, recarregar) dentro da janela separada: ficam no
  menu da conta na janela principal.
- Arrastar a conta para fora da janela.

## Requisitos

- **R1.** "Abrir em janela separada" (menu da conta e botão da barra de
  cima) deve abrir a conta numa janela própria do sistema, com o nome da
  conta no título e o tamanho da área de conteúdo atual.
- **R2.** Conta pelo site: a mesma página passa para a janela nova, sem
  recarregar (a conversa aberta continua). Conta pelo leitor do Papeo
  (e-mail, Talk): a janela tem a própria tela do leitor, criada ao abrir e
  desfeita ao fechar.
- **R3.** Fechar a janela separada, ou "Voltar para a janela principal",
  devolve a conta à janela principal (pelo site, a página continua
  carregada). No macOS, devolver e separar outra conta imediatamente
  deve preservar as duas páginas, inclusive ao acordar uma conta hibernada.
  Uma devolução só pode mover a página e fechar a janela da abertura que
  a iniciou. Eventos atrasados não podem interferir em uma nova abertura.
- **R4.** Na janela principal, escolher a conta separada (barra lateral,
  aviso, busca) traz a janela dela para a frente; a conta separada sai da
  tela dividida e não entra nela.
- **R5.** A conta separada conta como "na tela" (não hiberna sozinha); com
  a janela dela em foco, não há aviso da conversa aberta nela. Ao devolver,
  o tempo de inatividade recomeça. Ao separar, a janela principal pode
  mostrar um leitor ou site já carregado, sem acordar sites hibernados.
- **R6.** Com o Papeo bloqueado, as janelas separadas somem e voltam ao
  desbloquear. Proteção de tela e tema valem para elas também.
- **R7.** Remover, hibernar ou apagar os dados da conta fecha a janela
  separada antes.
- **R8.** Sem janela separada, nada muda (nenhum custo).
- **R9.** "Abrir no site" e "Configurar e-mail" do leitor separado devem ser uma chamada só que o backend completa (`mail_show_site`; `attach_service(id, configure)` pede o diálogo à principal), porque a janela separada some no meio.
- **R10.** Falha ao criar o leitor da janela separada tira o rótulo do mapa; o estado inicial da janela não substitui um evento mais novo; "Liberar memória" não sugere conta à vista (separada ou em metade da tela).

## Design

- **Estado** (`state.rs`, só na memória): `Inner.detached: HashSet<id>`,
  `Inner.detached_focus` (conta cuja janela está em foco) e
  `detached_hidden` (escondidas pelo bloqueio). `on_screen` inclui as
  separadas; `in_main` é a janela principal (ativa ou tela dividida); o
  aviso some com a principal em foco (`in_main`) ou a janela separada da
  conta em foco (`notify.rs`). `ServiceView.detached`.
- **Módulo** `src-tauri/src/detach.rs`: janela `win-<id>-<n>` (número
  novo a cada abertura). O site passa para ela e volta antes de a janela
  fechar. `move_view` executa `Webview::reparent` na thread da interface,
  sem o lock de estado, para que a espera pela transferência não impeça
  a própria interface de processar eventos de foco ou tamanho. No macOS,
  a devolução programática observa o evento de destruição da janela antes
  de concluir na thread de trabalho, com prazo limitado e sem esperar na UI.
  A janela nativa permanece retida até o evento de destruição, inclusive
  ao fechar pelo sistema, para impedir a reutilização prematura de seu
  endereço pelo identificador do Tao.
  O leitor usa uma webview local `rd-<id>` com a interface montando
  só o leitor (`DetachedReader.svelte`, `__PAPEO_VIEW = "reader"`).
  `create_service_webview` entrega a webview nova (recarregar, acordar) à
  janela separada (`adopt`).
- **Comandos:** `detach_service(id)`, `attach_service(id)` (capability
  `default`, que passa a valer também para `rd-*`; `api.ts`, `devMock.ts`).
- **Concorrência:** janelas e webviews criadas, movidas e fechadas sempre
  sem `AppState::lock()`.
- **Peso:** site: só a janela (a página é a mesma). Leitor: uma segunda
  interface (~30–60 MB) enquanto a janela existir.

## Tarefas

1. [x] Estado, módulo e comandos.
2. [x] Interface: menu, botão, marca na barra lateral, leitor separado.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1–R8 | não verificado no app | — | — |
| Concorrência, ACL | revisão crítica independente: sem deadlock; `rd-*` não fica ao alcance de sites (ids de serviço são `svc-` + hex). Corrigidos: restaurar backup e "Esqueci o PIN" fecham as janelas separadas; trocar site/leitor (IMAP, Talk) volta à principal; rótulo novo a cada janela (o fechamento atrasado de uma não desfaz a nova); limite de memória não recarrega conta separada; bloqueio durante a abertura; site do leitor escondido; desfaz a abertura se falhar; janela principal fechada de vez fecha as separadas | — | — |
| R3, R5 | `--perf` separa e devolve um site ativo e outro hibernado e verifica que a outra conta sob demanda continua fechada | Release em 12/12/2026, 13 de 14 rodadas passaram. Uma falha em `Webview::reparent` ao devolver a conta hibernada. | Três rodadas em release passaram. |
| R3, R5 | Estresse local de 100 ciclos de trocas imediatas, conferindo o destino das duas páginas a cada ciclo. | **Falhou** com `RecvError` nos ciclos 14, 10 e 8. O lote anterior também falhou. Aguardar `WindowEvent::Destroyed` somente no teste permitiu 300 ciclos completos. Em 12/12/2026, a correção inicial passou nos 100 ciclos imediatos sem espera na sonda. Com a proteção final de identidade nativa em `8f85995`, passaram os 100 ciclos imediatos, o fechamento pelo sistema e a devolução simultânea à reabertura. A etapa posterior de restauração adaptativa excedeu 30 s nessa execução modificada. | 100 ciclos completos, sem espera adicional. |
| R3, R5 | Em 2026-12-12, a cópia de teste sobrepôs `Restart::Resume` à separação e à devolução. Conferiu o destino e uma resposta HTTP da página local após cada operação. | não verificado | 24/24 transferências, 19 reinícios e 5 retomadas dispensadas. Sem suspender o computador. |
| R3 | `only_the_current_window_can_be_returned_once` e autoteste nativo do lote 0.30.0 | A sonda confirmou que a página voltou à principal após a disputa entre separar e devolver. | Teste da geração da janela e `--perf` passaram, inclusive na restauração de três contas. |
| R9, R10 | `DetachedReader.svelte`, `detach::build_window`, `homeState.onScreen` | não verificado no app | não verificado |
