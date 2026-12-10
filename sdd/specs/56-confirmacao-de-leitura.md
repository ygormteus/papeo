# 56 — Confirmação de leitura no e-mail

- **Estado:** implementada (pedido do usuário, 2026-12-09; conferência com contas reais pendente)
- **Versão:** 0.29.0
- **Relacionadas:** 09 (leitor de e-mail), 16 (envio com desfazer), 18
  (rascunhos), 41 (envio agendado), 42 (e-mail sem rede), 55 (mensagem em
  janela)

## Problema

Relato de quem usa o leitor de e-mail (0.22.1): falta "aquela confirmação
de recibo e leitura", para saber se a pessoa viu o e-mail. Hoje o Papeo não
pede a confirmação ao enviar nem responde quando alguém a pede.

## Fora do escopo

- Confirmação de **entrega** (o servidor avisar que entregou): depende de
  cada servidor aceitar o pedido (DSN) e a maioria dos provedores o ignora.
- Garantia: quem recebe pode recusar, e muitos programas e webmails nunca
  respondem. A falta da confirmação não quer dizer que não leram.
- Marcar o e-mail enviado como "lido" quando a confirmação chega: ela
  chega como um e-mail comum na caixa de entrada.
- Responder sozinho ("sempre confirmar"): o Papeo sempre pergunta.
- Pedir confirmação em todos os e-mails por padrão.
- Pedir a confirmação para outro endereço que não o da conta.

## Requisitos

- **R1.** O editor de e-mail deve oferecer "Confirmação de leitura",
  desligada a cada e-mail novo. Onde estiver ligada, o e-mail enviado deve
  pedir a confirmação para o endereço da conta (cabeçalho
  `Disposition-Notification-To`). Em conta cujo endereço não pode ir nesse
  cabeçalho (fora do ASCII, domínio sem ponto), o envio é recusado com o
  motivo, e o rascunho é salvo sem o pedido.
- **R2.** A escolha deve acompanhar o e-mail até o envio: salvar e reabrir
  o rascunho, desfazer o envio, agendar, editar o agendado e passar o
  editor para a janela a mantêm.
- **R3.** Quando a pessoa abrir uma mensagem recebida que pede confirmação
  e ainda não foi respondida, o Papeo deve mostrar um aviso com quem a pede
  e para qual endereço ela vai, e as escolhas "Enviar confirmação" e "Não
  enviar". Nunca envia sem o clique.
- **R4.** O aviso de R3 não deve aparecer em Enviados, Rascunhos e Spam,
  em mensagem da própria pessoa (endereço da conta ou "Meus endereços"),
  na cópia guardada sem rede, nem na janela da mensagem (spec 55). Pedido
  que não seja um endereço só, simples (lista, grupo, forma estranha,
  cabeçalho repetido), é ignorado; mensagem que já é uma confirmação de
  leitura não pede outra.
- **R5.** Quando a pessoa escolher "Enviar confirmação", o Papeo deve
  enviar ao endereço pedido uma confirmação de leitura no formato padrão
  (RFC 8098: texto legível e a parte `message/disposition-notification`
  com `manual-action/MDN-sent-manually; displayed`), a partir do que o
  servidor diz da mensagem naquela hora (não do que a tela mostra), e
  avisar se o envio falhar (o aviso de R3 continua). O Papeo não guarda
  cópia dela nos Enviados.
- **R6.** Depois de "Enviar confirmação" ou "Não enviar", o Papeo deve
  marcar a mensagem no servidor (`$MDNSent`) e não perguntar de novo; se o
  servidor não guardar a marca, não pergunta de novo até o Papeo ser
  fechado.
- **R7.** Se a mensagem não pedir confirmação ou já tiver sido respondida
  (em outra janela, em outro programa), então o Papeo não deve enviar
  nada: diz o motivo e tira o aviso. Se a resposta estiver em curso
  (segundo clique), recusa e o aviso continua.
- **R8.** Se o servidor de envio parar de responder depois de receber a
  confirmação (ela pode ter saído), então o Papeo deve dizer isso, dar o
  pedido por respondido (R6) e não oferecer outro envio: uma segunda
  confirmação duplicaria, e não há cópia para conferir.

## Perguntas

- [x] O relato fala em "recibo e leitura". A confirmação de entrega ficou
  fora (ver "Fora do escopo"). Vira uma spec à parte, depois de medir
  quais provedores honram o pedido (Ygor, 2026-12-10).
- [x] Provedor que guarda sozinho tudo o que sai pelo SMTP (Gmail) guarda
  também a confirmação nos Enviados; o Papeo não a apaga de lá. Aceito
  (Ygor, 2026-12-10).

## Design

- **Módulos:**
  - `crates/papeo-core/src/mailbox.rs`: `receipt_address` (um endereço só,
    ASCII), `MessageView.receipt_to` (vazio com a marca `$MDNSent`),
    `DraftView.receipt`, `receipt_report` (as duas partes do relatório,
    puro), `Reader::receipt_header` (cabeçalho e marca, sem baixar o corpo)
    e `Reader::mark_receipt`; `fetch_raw` passa a devolver também a marca.
  - `src-tauri/src/mailbox.rs`: `Draft.receipt` (cabeçalho no `build_as`,
    também no rascunho salvo), `OpenedDraft.receipt`, `receipt_applies`
    (R4), `receipt_message` (a mensagem a partir do relatório), `receipt`
    (o comando) e `submit` (o envio pelo SMTP da conta, tirado do
    `send_checked` sem mudar o que ele faz).
  - Interface: opção no rodapé do `MailComposer.svelte`; aviso no
    `mail/MailMessage.svelte`; `MailReader.svelte` chama o comando e tira
    o pedido da mensagem aberta e da guardada na tela.
- **Dados persistidos:** `Draft.receipt` (`serde(default)`, `false`) entra
  nos arquivos da espera do envio (`outbox/`) e do envio agendado; arquivo
  antigo lê `false`. A cópia guardada sem rede não leva o pedido
  (`mail_offline::put_in` o tira): o formato dela não muda.
- **Comandos e permissões:** `mail_receipt(id, folder, uid, validity,
  send)` em `COMMANDS`, capability `default`, `api.ts`, `devMock.ts`.
  Recusado com o app bloqueado. O destino não é argumento. Devolve nada
  (respondido) ou um texto para mostrar (respondido, com algo a dizer: R7,
  R8); erro quer dizer que nada saiu e o aviso continua.
- **Concorrência:** como os outros comandos de e-mail (`blocking`, a
  conexão de leitura da conta); o SMTP roda fora do lock do estado. Um
  registro próprio na memória (`RECEIPTS`: conta, pasta, geração, UID →
  em curso ou respondida) reserva a resposta antes de qualquer rede: o
  segundo pedido da mesma mensagem para ali (R7). A reserva vira
  "respondida" quando o comando termina sem erro (inclusive R8) e é solta
  quando nada saiu. O lock dele nunca é segurado durante rede nem junto do
  `AppState::lock()`. Erro de rede ao conferir as pastas (R4) sobe como
  erro do comando (e da abertura da mensagem), para a conexão ser trocada:
  numa conexão recém-aberta, a mensagem que pede confirmação pode falhar
  ao abrir já marcada como lida no servidor; tentar de novo resolve. Se o
  comando parar no meio por um erro inesperado, a reserva é solta.
- **Segurança e privacidade:** responder revela que a pessoa leu e quando;
  por isso só com clique, com o endereço à vista (quem manda pode pedir a
  confirmação para outro endereço). O relatório vai só para o endereço do
  cabeçalho relido no servidor, aceito apenas se for um endereço só e
  simples; assunto e identificador da original entram limpos (sem
  caracteres de controle; o texto legível vai em base64), de modo que não
  viram linhas do relatório nem cabeçalhos. A confirmação nunca pede
  confirmação. Spam nunca mostra o aviso. O remetente do envelope é o da
  conta (servidores de envio recusam remetente vazio de quem está
  autenticado). O relatório diz `Reporting-UA: Papeo`, sem versão nem nome
  do computador.
- **Plataformas:** igual nas duas.

## Tarefas

1. [x] Núcleo: endereço do pedido, marca, relatório (R3–R7) — testes
   `receipt_request_is_a_single_plain_address`,
   `receipt_report_follows_the_standard`,
   `receipt_mark_is_read_and_written`.
2. [x] App: `Draft.receipt`, `mail_receipt`, ACL (R1, R2, R5–R7) — testes
   `receipt_is_asked_only_when_chosen`,
   `receipt_message_is_a_standard_report`, `receipt_is_answered_once`;
   `tests/capabilities.test.mjs`.
3. [x] Interface: opção no editor e aviso na mensagem (R1–R4) — mock.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R2 | `receipt_is_asked_only_when_chosen` (cabeçalho só com a escolha, no envio e no rascunho; rascunho lido de volta; arquivo antigo não pede; conta com endereço que não serve: envio recusado, rascunho sem o pedido); mock no navegador (opção desligada no e-mail novo, com destaque quando ligada, mantida ao desfazer o envio; claro e escuro). Sem teste: agendar, editar o agendado e a janela do editor (mesmo `Draft`/`ComposeStart`) | não verificado no app | testes no Windows; não verificado no app |
| R3, R4 | `receipt_request_is_a_single_plain_address` (um endereço só; lista, grupo, quebra de linha, formas estranhas, cabeçalho repetido e confirmação que pede confirmação ignorados; a cópia guardada não leva o campo); mock no navegador (aviso com quem pede e o endereço, inclusive quando é outro; duas escolhas alcançáveis pelo teclado; sem aviso em mensagem sem pedido e na janela da mensagem; 1280×800 e 960×600, claro e escuro, inglês). Sem teste: `receipt_applies` (pasta e mensagem própria) | não verificado no app | não verificado no app |
| R5 | `receipt_report_follows_the_standard` (as duas partes, 7bit, assunto e identificador hostis); `receipt_message_is_a_standard_report` (destinatário e remetente do envelope, `multipart/report`, sem pedir confirmação); mock (falha do envio à vista, aviso continua). Envio real por SMTP: não verificado | não verificado | não verificado |
| R6, R7 | `receipt_mark_is_read_and_written` (a marca lida no cabeçalho e ao abrir, gravada com `UID STORE`, erro do servidor devolvido); `receipt_is_answered_once` (reserva, segundo pedido, soltar e manter); mock (não pergunta de novo depois de enviar ou recusar). Sem teste: o comando inteiro contra um servidor | não verificado | não verificado |
| R8 | mock no navegador (`?recibotalvez`: o texto aparece e o aviso some). Sem teste: o caminho no backend (SMTP sem resposta) | não verificado | não verificado |
