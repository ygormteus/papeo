# 38 — E-mail fiel ao enviado e vários rascunhos abertos

- **Estado:** implementada (conferência no app nativo pendente)
- **Versão:** 0.22.0
- **Relacionadas:** 09 (leitor), 18 (rascunhos), 28 (leitor completo),
  32 (janela separada)

## Problema

Pedidos de usuários do leitor de e-mail do Papeo:

1. Quem escreve um e-mail e precisa consultar outro perde o editor: abrir
   outra mensagem fecha o editor (o texto vai, calado, para a pasta
   Rascunhos do servidor, e se perde quando a conta não tem essa pasta).
2. Alguns e-mails chegam "com o texto diferente":
   - acentos trocados ("OperaÃ§Ã£o") quando o remetente manda UTF-8
     rotulado como Latin-1/US-ASCII, ou `�` quando manda Latin-1 sem
     charset ou rotulado como UTF-8 (e no HTML que só declara o charset na
     `<meta>`). A correção já existia no assunto, não no corpo;
   - fundo e estilo do `<body>` (cor, `bgcolor`, classe) somem na limpeza
     do HTML, e o `overflow-wrap: anywhere` do quadro encolhe colunas de
     tabela e quebra palavras no meio.

## Fora do escopo

- Arrastar o editor entre a janela separada e as abas, ou trazer de volta
  da janela para uma aba.
- Lembrar editores abertos entre aberturas do app (o rascunho fica no
  servidor, como hoje).
- Detecção estatística de charset (só as regras de R7).
- O mesmo rascunho aberto em duas janelas do editor (ou numa janela e numa
  aba): a deduplicação de R3 vale só para as abas do leitor.
- Webmail pelo site (o site cuida da própria exibição).

## Requisitos

### Vários rascunhos (pedido 1)

- **R1.** Onde `mailCompose` for `tab` (padrão), quando a pessoa abrir
  outra mensagem, pasta ou busca com um editor aberto, o leitor deve
  manter o editor intacto numa aba no rodapé da área da mensagem
  ("✎ assunto" ou "Nova mensagem"), sem fechar nem salvar às pressas.
- **R2.** Clicar na aba deve voltar ao editor como estava (texto, anexos,
  cursor do rascunho no servidor); "Escrever", "Responder" e "Encaminhar"
  abrem um editor novo em outra aba. Até 6 editores por leitor; no
  limite, o leitor avisa e não abre outro.
- **R3.** Fechar, enviar ou descartar um editor deve tirar só a aba dele.
  Abrir da pasta Rascunhos um rascunho que já está numa aba deve mostrar
  essa aba, sem abrir uma segunda cópia.
- **R4.** Onde `mailCompose` for `window`, "Escrever", "Responder",
  "Encaminhar" e abrir um rascunho devem abrir o editor numa janela
  própria do sistema ("Escrever — conta"), que fica aberta enquanto a
  pessoa usa o leitor. Um e-mail devolvido (desfeito, falhou) continua
  voltando numa aba do leitor.
- **R5.** O editor em aba deve ter "Abrir em janela separada": o conteúdo
  (com anexos e o token do rascunho no servidor) passa para a janela e a
  aba some, sem criar um segundo rascunho no servidor.
- **R6.** A janela do editor deve sumir com o Papeo bloqueado e voltar ao
  desbloquear, seguir o tema e a proteção de tela, e fechar ao apagar os
  dados ou restaurar um backup. Fechar a janela salva o rascunho como o
  "Fechar" do editor (com erro, a janela não fecha, nem num segundo
  clique). Bloquear não desmonta o editor (nem as abas do leitor em
  janela separada). Sair do app com texto não salvo numa janela do editor
  pede o "Fechar" dela antes, como nas planilhas (se ele falhar, a saída
  para). Com espera para desfazer, a janela mostra o "Desfazer" do próprio
  envio até o e-mail sair; desfeito pela janela, ele volta ao editor dela;
  com falha, volta numa aba do leitor (R4). Em conta sem pasta Rascunhos,
  fechar só passa com "Descartar" ou com o envio.

### Texto e formatação (pedido 2)

- **R7.** O leitor deve decodificar corpo, prévia da lista e assunto assim:
  sem charset, com UTF-8 ou com charset desconhecido, UTF-8, com cada
  trecho inválido lido como Windows-1252; rotulado como Latin (ISO-8859-1/2/15,
  Windows-1250/1252, US-ASCII) mas formando UTF-8 válido com acentos,
  UTF-8; os demais charsets como rotulados. No HTML sem charset no
  cabeçalho da parte, vale o da `<meta>` (UTF-16 declarado ali vale
  UTF-8). Na prévia da lista (primeiros 2 KB), um caractere cortado no fim
  sai sem estragar o resto.
- **R8.** O HTML limpo deve manter `bgcolor`, `text`, `style` e `class` do
  `<body>` num invólucro `div.papeo-body` (com a mesma limpeza e a mesma
  detecção de conteúdo de fora), e o quadro deve usar
  `overflow-wrap: break-word`.

## Design

- **R1–R3 (`MailReader.svelte`):** `composing` vira a lista `drafts`
  (`{ key, start, title }`) e `shown` (chave do editor à vista ou `null`).
  Cada editor fica montado (`{#each}` por chave) e o que não está à vista
  ganha `hidden`; a barra de abas aparece com algum editor fora de vista
  ou mais de um aberto. Os atalhos do leitor que hoje olham `composing`
  passam a olhar o editor à vista. O título da aba vem do
  `ontitle(subject)` do editor.
- **R4–R6 (`compose_window.rs`):** janela `mc-<n>` (rótulo novo a cada
  abertura) com a interface montando só o editor (`ComposeWindow.svelte`,
  `__PAPEO_VIEW = "compose"`). O início (`ComposeStart`, até 40 MB, com
  anexos em base64) fica num mapa `rótulo → (conta, início)` com lock
  próprio, nunca junto do `AppState::lock()`; a janela o busca uma vez com
  `mail_compose_start` (identificada pelo rótulo da webview).
  `mail_compose_window(id, start)` exige conta com leitor, modo permitido,
  identidade em `start.owner` e desbloqueio. A [spec 62](62-central-e-comunicacao.md)
  estende a pausa aos editores em aba. O PIN e a saída do modo interrompem
  ações interativas que ainda esperam leituras de arquivos ou salvamentos.
  Envios já aceitos pela fila mantêm suas verificações próprias.
  Fechar pela barra da janela: `CloseRequested` impede e pede à interface
  (`mail-compose-close`), que roda o "Fechar" do editor e chama
  `mail_compose_close`. A interface informa o texto não salvo
  (`mail_compose_dirty`); com ele, o fechar nunca força. Os editores
  entram em `sheets::all_documents` (saída do app e atualização). `sync_lock` esconde/mostra (chamado do
  `apply_layout`, como planilhas); `close_all` no apagar dados e no
  restaurar backup.
- **R5 (`MailComposer.svelte`):** `onpopout(start)` espera leituras e o
  salvamento em curso, exporta o estado (com `draftToken`, `replaces` e
  `unsaved`) e marca o editor como encerrado (a desmontagem não salva de
  novo).
- **R7–R8 (`papeo_core::mailbox`):** `decode_text`, `part_text`,
  `body_text`/`body_html`/`body_preview`, `subject_of` (cabeçalho cru em
  8 bits) e `body_wrapper`/`tag_attributes` em `sanitize_html`.
- **Dados persistidos:** `Settings.mail_compose` (`tab` | `window`,
  padrão `tab`; arquivo antigo lê `tab`). Entra no backup e na
  sincronização como as outras preferências.
- **Comandos e permissões:** `mail_compose_window`, `mail_compose_start`,
  `mail_compose_close`, `mail_compose_dirty` em `COMMANDS` e na capability `default`, que passa
  a valer também para `mc-*` (interface local, como `rd-*`; ids de serviço
  são `svc-` + hex). `set_preferences` aceita `mailCompose`. `api.ts` e
  `devMock.ts`.
- **Concorrência:** janela criada e fechada sem `AppState::lock()`; o mapa
  tem mutex próprio, solto antes de qualquer chamada de janela.
- **Segurança:** a janela é interface local (sem site remoto); o início
  fica só na memória e sai do mapa ao ser lido ou ao fechar a janela.
- **Peso:** cada janela é uma segunda interface (~30–60 MB) enquanto
  existir.

## Tarefas

1. [x] R7–R8 no núcleo e no quadro — testes
   `body_charset_follows_what_the_sender_used`,
   `raw_latin1_subject_is_read`, `body_style_survives_cleaning`.
2. [x] R1–R3 abas no leitor.
3. [x] Preferência `mail_compose` — teste `mail_compose_defaults_to_tab`.
4. [x] R4–R6 janela do editor.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1–R3 | `pnpm check`; navegador com `pnpm dev` (`?demo`, 1280×800 e 390×844, claro e escuro, teclado): aba mantém o texto ao abrir outra mensagem, segundo editor, fechar tira só a sua aba, Tab/Enter na aba com foco visível; corrigido: no estreito a barra de abas aparecia duas vezes na lista (`.view .toolbar` pegava a barra de formatação do editor escondido) | — | ok no app 0.24.0 (2026-12-06, conferência manual D1) |
| R4–R5 | navegador (`?demo`): "Abrir em janela separada" leva assunto, destinatário, texto e token ao `#compose` e tira a aba; preferência "Escrever e-mail" em janela abre o `#compose` direto | — | ok no app 0.24.0 (2026-12-06, conferência manual D2, D3) |
| R4–R6 | `cargo clippy -p papeo -D warnings` (Windows); revisão crítica independente (ACL, locks, sanitização sem defeito; corrigidos: bloqueio desmontava o editor, segundo clique fechava sem salvar, sair do app ignorava a janela, "Desfazer" sumia no modo janela, prévia cortada virava mojibake) | — | ok no app 0.24.0 (2026-12-06, conferência manual D4: bloqueio, sair e Desfazer na janela) |
| R7 | testes `body_charset_follows_what_the_sender_used`, `raw_latin1_subject_is_read` | — | ok no app 0.24.0 (2026-12-06, conferência manual D5) |
| R8 | teste `body_style_survives_cleaning` | — | ok no app 0.24.0 (2026-12-06, conferência manual D5) |
