# 55 — E-mail em janela própria e impressão

- **Estado:** implementada (pedido do usuário, 2026-12-09; conferência no app nativo pendente)
- **Versão:** 0.29.0
- **Relacionadas:** 09 (leitor de e-mail), 28 (leitor completo), 32 (leitor
  em janela separada), 38 (editor em janela), 42 (e-mail sem rede)

## Problema

Relato de quem usa o leitor de e-mail (0.22.1):

1. Não há como imprimir um e-mail. O Ctrl+P imprime a tela inteira do
   Papeo (barra lateral, lista e o pedaço da mensagem que cabe).
2. A mensagem só aparece na coluna da direita do leitor. E-mails longos ou
   largos ficam difíceis de ler e não há como abri-los maiores.

## Fora do escopo

- Arquivar, excluir, mover, marcar e encaminhar pela janela da mensagem:
  continuam no leitor.
- A janela acompanhar o que acontece com a mensagem depois de aberta
  (movida, excluída, marcada): ela mostra o que foi lido na hora.
- "Sempre mostrar imagens deste remetente" e "Descadastrar" pela janela.
- Escolher o que sai no papel (sem cabeçalho, só uma parte) e salvar em PDF
  por conta própria: vale o que o diálogo de impressão do sistema oferece.
- Imprimir várias mensagens de uma vez e imprimir a conversa inteira.

## Requisitos

- **R1.** Quando a pessoa pedir "Abrir em outra janela" numa mensagem
  aberta, ou der dois cliques numa mensagem da lista, o Papeo deve abrir a
  mensagem numa janela própria, que pode ser redimensionada e maximizada,
  com assunto, remetente, destinatários, data, anexos e o corpo ocupando a
  janela. Rascunhos não abrem assim (dois cliques continuam o rascunho,
  como um clique).
- **R2.** A janela da mensagem deve mostrar o corpo com as mesmas proteções
  do leitor (quadro sem scripts, imagens de fora bloqueadas até a pessoa
  pedir) e começar com as imagens como estavam no leitor.
- **R3.** Na janela da mensagem, a pessoa deve poder responder, responder a
  todos (abre o editor em janela, spec 38), abrir e salvar anexos, copiar
  um endereço e escrever para ele.
- **R4.** Quando a pessoa pedir "Imprimir" (no leitor ou na janela), ou
  apertar Ctrl+P (⌘P no Mac) com uma mensagem aberta e sem editor à vista,
  o Papeo deve abrir o diálogo de impressão do sistema só com a mensagem:
  assunto, De, Para, Cc, data, nomes dos anexos e o corpo inteiro, sem a
  interface do Papeo. Pedido pelo leitor, abre a janela da mensagem e
  imprime dela; a janela continua aberta depois.
- **R5.** A impressão deve respeitar a escolha de imagens da mensagem:
  bloqueadas na tela, bloqueadas no papel.
- **R8.** (novo) O cabeçalho impresso (quem mandou, para quem, quando) deve
  sair como o Papeo o leu: o estilo e o conteúdo do próprio e-mail não
  podem escondê-lo, reescrevê-lo nem cobri-lo.
- **R9.** (novo) Onde "proteger a tela" estiver ligado, o título da janela
  não deve mostrar o assunto (ele aparece na barra de tarefas); ligar a
  opção com janelas abertas tira o assunto do título delas.
- **R6.** Enquanto o Papeo estiver bloqueado, as janelas de mensagem devem
  ficar escondidas e não abrir nem imprimir (uma impressão que ainda
  esperava as imagens não sai); a janela que nasceu bloqueada mostra a
  mensagem ao desbloquear. Apagar os dados ou restaurar um backup as
  fecha. A [spec 62](62-central-e-comunicacao.md) restringe a leitura,
  a resposta, a impressão e os anexos à identidade da abertura. A janela
  oculta a mensagem fora do modo da conta e a descarta se o login mudar.
  Se a primeira leitura coincidir com uma pausa de modo, site ou PIN, a
  janela pede de novo a mensagem ao recuperar o acesso, uma vez por vez.
- **R7.** Se a mensagem for grande demais para passar à janela (40 MB com
  as imagens embutidas), então o Papeo deve avisar e não abrir.

## Perguntas

- [ ] No macOS a impressão sai pela janela inteira (o WKWebView não imprime
  um quadro sozinho): a mensagem pode ser cortada na virada de página em
  e-mails longos. Conferir num Mac (Ygor); se cortar, o caminho é montar a
  página de impressão fora do quadro. Conferir também, no WKWebView: se o
  corpo fica preso ao bloco dele (R8; em WebKit sem `contain` vale o
  `transform` de reserva) e se uma `@font-face` do e-mail, dentro da raiz
  isolada, não troca a letra do cabeçalho.

## Design

- **Módulos:**
  - `src-tauri/src/mail_view.rs` (novo): janelas `mv-N` (a mesma
    interface, `__PAPEO_VIEW = "mailview"`), registro `rótulo → identidade e conteúdo
    inicial de uso único` com lock próprio, nos moldes do `compose_window.rs`;
    `sync_lock`, `close_all`, `windows`.
  - `src/lib/MailWindow.svelte` (novo): monta `mail/MailMessage.svelte` em
    modo janela (`windowed`: só Responder, Responder a todos e Imprimir) e
    o quadro de impressão.
  - `src/lib/mail/print.ts` (novo, puro): `mailCsp` (a mesma política do
    quadro do leitor), `printDocument` (cabeçalho com tudo escapado e o
    lugar do corpo) e `printBody` (o que vai na raiz isolada do corpo).
  - `MailMessage.svelte`: botões "Abrir em outra janela" e "Imprimir";
    `MailList.svelte`: dois cliques; `MailReader.svelte`: Ctrl+P.
- **Dados persistidos:** nenhum. A mensagem vai da interface ao backend e à
  janela nova uma vez, só na memória.
- **Comandos e permissões:** `mail_view_window(scope, opening)`,
  `mail_view_start()` (entrega única à janela que chama) e
  `mail_view_print(step, seq)` (só janelas `mv-*`), em `COMMANDS`, na capability
  `default`, que passa a incluir as webviews `mv-*`; `api.ts` e
  `devMock.ts` (no navegador, a janela é `#mailview` numa aba nova).
- **Concorrência:** o registro tem lock próprio, nunca segurado junto do
  `AppState::lock()` nem durante chamadas de janela (criar, esconder,
  imprimir). Se o leitor estiver temporariamente inacessível durante a
  abertura, `mail_view_start` devolve apenas `waitingFor` com o id local.
  A janela confere o estado uma vez nessa pausa e aguarda a volta da
  conta mesmo que só receba o estado final. A troca de identidade encerra
  a janela. A impressão manual ou automática reserva uma autorização
  vinculada à conta. A conclusão a consome uma só vez, depois de carregar
  as imagens. Uma pausa na conta de origem invalida o pedido mesmo que o
  acesso volte nesse intervalo. Alterar outra conta preserva o pedido.
- **Segurança e privacidade:** o corpo continua num quadro `sandbox` sem
  scripts, com a mesma CSP (`default-src 'none'`). O quadro de impressão
  leva `allow-modals` para o diálogo de imprimir abrir; sem
  `allow-scripts`, o conteúdo do e-mail não ganha nada com isso. O
  cabeçalho impresso é texto escapado. O `sanitize_html` deixa passar
  `<style>`, `class` e `style`: na tela isso não alcança o cabeçalho (ele
  fica fora do quadro), mas na página de impressão os dois estão no mesmo
  documento. Por isso o corpo em HTML entra numa raiz isolada (shadow
  root, posta pela janela depois de o quadro carregar), dentro de
  `.papeo-print-body` (`position: relative; contain: layout; overflow:
  clip`): o CSS do e-mail só vale lá dentro e nada que ele posicione sai
  do bloco do corpo (R8). As webviews dos sites não alcançam os comandos
  novos. A janela respeita "proteger a tela" e o bloqueio.
- **Plataformas:** no Windows (WebView2) imprime-se o quadro
  (`contentWindow.print()`), que pagina o e-mail como documento próprio. No
  macOS o WKWebView não tem `print()` pelo JavaScript: `mail_view_print`
  imprime a janela (`WebviewWindow::print`), e o CSS de impressão esconde a
  tela e mostra o quadro de impressão na altura inteira.

## Tarefas

1. [x] `print.ts` (R4, R5) — teste: `tests/mail-print.test.mjs`.
2. [x] `mail_view.rs`, comandos e ACL (R1, R6, R7, R9) — teste:
   `tests/capabilities.test.mjs` (os comandos usados estão na capability);
   `cargo test -p papeo --lib mail_view` (título).
3. [x] `MailWindow.svelte`, botões, dois cliques e Ctrl+P (R1–R4) —
   conferência no mock.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1–R3 | mock no navegador (janela `#mailview`: só Responder, Responder a todos e Imprimir; assunto, corpo no quadro sem scripts; responder abre o editor; dois cliques abrem a mensagem clicada; janela mínima 460×380; claro e escuro) | não verificado no app | não verificado no app |
| R4, R5 | `tests/mail-print.test.mjs` (cabeçalho escapado, CSP, texto puro); mock no navegador: Ctrl+P no leitor abre a janela imprimindo; página de impressão com `allow-modals` (sem ele o navegador recusa o `print()`; com ele e `inert`, o `print()` do quadro dispara `beforeprint`/`afterprint`); e-mail de 220 parágrafos sai inteiro em várias páginas pelo quadro (caminho do Windows) e pela janela com o CSS de impressão (caminho do macOS), no Chromium | não verificado (WKWebView; ver Perguntas) | não verificado (diálogo do WebView2) |
| R6 | leitura do código (`sync_lock`, `close_all`, recusa com o app bloqueado, nova busca ao desbloquear) | não verificado | não verificado |
| R7 | leitura do código (`OPENING_MAX`) | não verificado | não verificado |
| R8 | `tests/mail-print.test.mjs` (o HTML do e-mail não entra na página do cabeçalho; assunto hostil no título); mock no navegador: e-mail com CSS que esconde o cabeçalho, zera a fonte e posiciona blocos por cima não muda o cabeçalho nem o cobre; o corpo preso continua quebrando entre páginas sem partir blocos (Chromium) | não verificado (WKWebView) | não verificado no app |
| R9 | teste `window_title_is_the_subject_and_the_account`; leitura do código (`hide_subjects` ao ligar a opção) | não verificado | não verificado |
