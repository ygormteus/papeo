# 61 — Confirmação de entrega no e-mail

- **Estado:** implementada (aprovada pelo Ygor, 2026-12-10; conferência com
  contas reais e no app nativo pendente)
- **Versão:** 0.29.0
- **Relacionadas:** 56 (confirmação de leitura), 41 (envio agendado e fila
  de saída), 38 (rascunhos)

## Problema

O relato que levou à spec 56 pedia "recibo e leitura": saber que o e-mail
chegou e que a pessoa viu. A spec 56 entregou a confirmação de leitura e
deixou a de entrega de fora, porque ela depende de o servidor de envio
aceitar o pedido (DSN, RFC 3461) e de o servidor de quem recebe devolvê-lo.
O Ygor pediu uma spec à parte "depois de medir quais provedores honram o
pedido" (2026-12-10).

## Medição (2026-12-10)

O que cada servidor de envio anuncia no `EHLO`, depois do TLS e sem login,
medido deste computador:

| Servidor de envio | Porta | Anuncia `DSN` |
|---|---|---|
| Outlook.com e Microsoft 365 (`smtp-mail.outlook.com`, `smtp.office365.com`) | 587 | sim |
| iCloud (`smtp.mail.me.com`) | 587 | sim |
| UOL (`smtp.uol.com.br`) | 587 | sim |
| Locaweb (`email-ssl.com.br`) | 587 | sim |
| KingHost (`smtp.kinghost.net`) | 587 | sim |
| Gmail (`smtp.gmail.com`) | 587 | não |
| Yahoo (`smtp.mail.yahoo.com`) | 587 | não |
| Terra (`smtp.terra.com.br`) | 587 | não |
| Hostinger (`smtp.hostinger.com`) | 465 | não |
| Titan (`smtp.titan.email`) | 465 | não |
| Zoho (`smtp.zoho.com`) | 465 | sem resposta conclusiva |

Isto mede só a metade que dá para medir sem conta: se o servidor **aceita**
o pedido. Falta a outra metade: se, aceitando, ele (ou o servidor de quem
recebe) **devolve** a confirmação. Isso só se mede enviando de contas reais
para contas reais, e não foi feito. Alguns servidores podem anunciar outra
coisa depois do login; também não foi medido.

## Fora do escopo

- Garantia de entrega: a confirmação diz que um servidor aceitou a
  mensagem, não que a pessoa leu (isso é a spec 56) nem que ela não caiu no
  lixo eletrônico.
- Pedir a confirmação por padrão em todas as mensagens.
- Confirmação de entrega para mensagens enviadas por outros programas.

## Requisitos

- **R1.** No editor de e-mail, a pessoa deve poder pedir a confirmação de
  entrega daquela mensagem, numa opção separada da confirmação de leitura e
  desligada por padrão.
- **R2.** Quando a mensagem for enviada com a opção ligada e o servidor de
  envio anunciar `DSN`, o Papeo deve pedir, para cada destinatário (Para,
  Cc e Cco), aviso de entrega, de falha e de atraso, e pedir de volta só os
  cabeçalhos da mensagem.
- **R3.** Se o servidor de envio não anunciar `DSN`, ou anunciar e recusar
  o pedido antes de receber a mensagem, então o Papeo deve enviar a
  mensagem sem o pedido e dizer isso à pessoa depois do envio, numa
  notificação com o nome da conta. Vale igual para o envio na hora, depois
  da espera para desfazer, agendado e da fila sem rede.
- **R4.** A opção deve acompanhar a mensagem no rascunho guardado, no envio
  agendado e na fila de saída sem rede. Arquivo de antes da opção não pede.
- **R5.** Quando a pessoa abrir um relatório de entrega (mensagem
  `multipart/report` com a parte `message/delivery-status`), o leitor deve
  mostrar em uma linha, por destinatário (até 20), o que o servidor disse:
  entregue, repassada a um servidor que não confirma, entregue a uma lista,
  atrasada ou não entregue (com o motivo que o servidor deu), sem esconder
  o relatório original. Vale também para o aviso de falha que chega sem
  ter sido pedido.
- **R6.** Junto da opção, o editor deve dizer que a confirmação depende dos
  servidores e pode nunca chegar, e que a falta dela não quer dizer que a
  mensagem não chegou.
- **R7.** Com a opção desligada, o envio não deve mudar em nada: os mesmos
  comandos de antes vão ao servidor.

## Perguntas

- [x] Vale construir com a medição acima? Quem envia pelo Gmail, Yahoo,
  Terra, Hostinger ou Titan não teria o recurso (R3 só avisaria). Sim,
  deixando o alerta (Ygor, 2026-12-10).
- [x] Medir com contas reais se a confirmação volta (de uma conta que
  anuncia `DSN` para uma do mesmo provedor e para uma do Gmail): o Ygor
  faz depois, com o recurso pronto (2026-12-10). Não bloqueia o código; o
  resultado entra aqui, na tabela da medição.
- [x] R3: enviar sem o pedido e avisar depois, ou perguntar antes de
  enviar? Enviar e avisar (Ygor, 2026-12-10).
- [x] R5 entra na primeira entrega, ou primeiro só o pedido? Já na primeira
  entrega (Ygor, 2026-12-10).

## Design

- **Módulos:** `src-tauri/src/mailbox.rs`: `Draft` ganha `delivery: bool`
  (como `receipt`, spec 56); `smtp_deliver` já usa a conexão de baixo nível
  do `lettre` (`SmtpConnection`). Só com a opção ligada: depois do TLS e
  antes do login, um `EHLO` a mais lê se o servidor anuncia `DSN` (o
  `lettre` 0.11 não guarda essa extensão em `ServerInfo`; recusa desse
  `EHLO` conta como "não anuncia"; sem resposta, ou com 421, a conexão é
  refeita sem a pergunta; as duas ficam na fase que nunca deixa dúvida);
  anunciando, a transação é montada aqui (`Mail::new` com `RET=HDRS` e
  `ENVID`, `Rcpt::new` com `NOTIFY=SUCCESS,FAILURE,DELAY` e `ORCPT`, `DATA`
  e o corpo, com a classe das respostas ao `DATA` e ao corpo conferida
  como o `lettre` confere), nas mesmas duas fases da spec 41 (R11).
  Qualquer recusa do servidor (resposta 4xx ou 5xx) no `MAIL` ou num
  `RCPT`, antes do `DATA`: `RSET` e o envio comum do `lettre`, sem o
  pedido (R3). O código não diz se a recusa era do pedido: a que não era
  (destinatário inexistente) volta igual do envio comum, e se nem o `RSET`
  passa vale a recusa que o servidor deu. Assim a opção não faz falhar um
  envio que sairia sem ela.
  Mensagem ou endereço fora do ASCII sem a extensão que o servidor exige:
  o envio comum do `lettre`, que já recusa com o erro de sempre.
  `send_checked` avisa por `scheduled::notice` quando o pedido não foi.
  `crates/papeo-core/src/mailbox.rs`: `DELIVERY_HEADER` (rascunho),
  `delivery_report` (a parte `message/delivery-status`: `Final-Recipient`
  ou `Original-Recipient`, `Action`, `Status`, `Diagnostic-Code`) e
  `MessageView.delivery`. Interface: `MailComposer.svelte` (a opção ao lado
  da de leitura) e `mail/MailMessage.svelte` (as linhas do relatório).
- **Dados persistidos:** no rascunho do servidor, o cabeçalho próprio
  `X-Papeo-Delivery` (só no rascunho, nunca na mensagem enviada; a spec 56
  usa o cabeçalho do próprio pedido, que aqui não existe). O envio
  agendado e a fila de saída guardam o rascunho: campo novo `delivery` com
  `serde(default)`, sem mudar a versão. `MessageView.delivery` (as linhas
  do relatório) entra na cópia guardada sem rede com `serde(default)`:
  cópia de antes abre sem as linhas.
- **Comandos e permissões:** nenhum comando novo; `mail_send` e os que
  guardam rascunho recebem o campo novo (`MailDraft.delivery` em `api.ts`,
  mock).
- **Concorrência:** nada novo; o envio continua fora da thread principal.
- **Segurança e privacidade:** o pedido revela ao servidor de quem recebe
  que o remetente quer o aviso; `ENVID` não leva dado da pessoa (um
  identificador ao acaso). O relatório é mensagem de fora, e qualquer um
  pode mandar um parecido: lido como dado, com limites (20 destinatários,
  200 caracteres por campo, destinatário só com forma de endereço, sem
  marcas invisíveis de direção do texto), mostrado como texto e
  apresentado como "o que o servidor informou", nunca como garantia do
  Papeo. O Papeo não liga o relatório a uma mensagem enviada.
- **Limites conhecidos:** o aviso da R3 é só a notificação do sistema; com
  as notificações do Papeo negadas ou em modo de foco, a pessoa não fica
  sabendo que o pedido não foi (o editor não recebe esse resultado).
  Servidor que aceita o pedido e nunca devolve a confirmação não tem como
  ser percebido (R6).
- **Plataformas:** igual nas duas.

## Tarefas

1. [x] Pedido no envio e a volta sem o pedido (R2, R3, R7) — testes com o
   servidor SMTP falso (`smtp_tests`).
2. [x] A opção no rascunho, no agendado e na fila (R1, R4) — teste de
   `build_as`/`draft_view`.
3. [x] Leitura do relatório (R5) — testes em `papeo-core`.
4. [x] Interface e mock (R1, R5, R6) — mock no navegador.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R6 | mock no navegador (opção desligada no e-mail novo, separada da de leitura, ligada pelo teclado e com destaque; aviso à vista só com ela ligada e na dica do botão; claro, escuro, janela estreita e inglês) | não verificado | não verificado |
| R2 | `delivery_is_asked_when_the_server_announces_it` (contra o servidor SMTP falso: `RET=HDRS`, `ENVID` ao acaso, `NOTIFY=SUCCESS,FAILURE,DELAY` e `ORCPT` no destinatário, um corpo só); `delivery_is_asked_for_every_recipient` (Para, Cc e Cco, corpo com acento); com o `+` do endereço em `xtext`. Sem teste: endereço fora do ASCII. Servidor real: não verificado | não verificado | não verificado |
| R3 | `delivery_falls_back_when_the_server_does_not_take_it` (servidor que não anuncia; servidor que anuncia e recusa no `MAIL` ou no `RCPT`: `RSET`, envio comum, a mensagem sai uma vez); `delivery_is_asked_for_every_recipient` (recusa no terceiro destinatário com dois aceitos: recomeça para os três); `delivery_question_without_answer_starts_over` (servidor que cai na pergunta: outra conexão, sem o pedido; o 421 nessa pergunta não tem teste); `delivery_request_keeps_the_two_phases` (falha antes da transação nunca vira dúvida; destinatário recusado e 421 com a conexão fechada continuam falha, sem corpo enviado); `delivery_request_checks_the_reply_class` (resposta da classe errada ao `DATA` ou ao corpo não conta como enviada). Sem teste: a notificação (precisa do app) e os quatro caminhos de envio, que passam todos por `send_checked` | não verificado | não verificado |
| R4 | `delivery_choice_stays_in_the_draft_only` (cabeçalho só no rascunho, lido de volta; arquivo antigo não pede; o campo vai e volta no JSON do agendado e da fila); `delivery_choice_comes_back_from_the_draft`; mock (o envio leva o campo, desfazer mantém a escolha, marcar a opção salva o rascunho e ele volta com ela ligada) | não verificado | não verificado |
| R5 | `delivery_report_is_read_per_recipient`, `delivery_report_has_limits_and_is_not_guessed` (as cinco respostas, `Original-Recipient` preferido, ação inventada e destinatário sem forma de endereço fora, marcas de direção do texto tiradas, limites de 20 linhas e 200 caracteres, mensagem que não é relatório fica sem linhas); mock (as cinco frases, motivo do servidor como texto, aviso de falha sem pedido, janela própria de 460×380, inglês). Relatório de servidor real: não verificado | não verificado | não verificado |
| R7 | `delivery_is_not_asked_without_the_choice` (os mesmos comandos de antes, com o servidor anunciando ou não, um `EHLO` só); mock (opção desligada: o envio não leva o pedido) | não verificado | não verificado |
