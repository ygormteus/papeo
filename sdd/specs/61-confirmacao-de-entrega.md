# 61 — Confirmação de entrega no e-mail

- **Estado:** proposta
- **Versão:** —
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
- **R3.** Se o servidor de envio não anunciar `DSN`, então o Papeo deve
  enviar a mensagem sem o pedido e dizer isso à pessoa depois do envio.
- **R4.** A opção deve acompanhar a mensagem no rascunho guardado, no envio
  agendado e na fila de saída sem rede.
- **R5.** Quando chegar um relatório de entrega (mensagem
  `multipart/report` com `delivery-status`), o leitor deve mostrar em uma
  linha, por destinatário, o que o servidor disse: entregue, repassada a um
  servidor que não confirma, atrasada ou falhou, sem esconder o relatório
  original.
- **R6.** Junto da opção, o editor deve dizer que a confirmação depende dos
  servidores e pode nunca chegar, e que a falta dela não quer dizer que a
  mensagem não chegou.

## Perguntas

- [ ] Vale construir com a medição acima? Quem envia pelo Gmail, Yahoo,
  Terra, Hostinger ou Titan não teria o recurso (R3 só avisaria). De quais
  provedores são as contas que pediram o recibo? (Ygor)
- [ ] Medir com contas reais antes do código: de uma conta que anuncia
  `DSN` (Outlook, iCloud, UOL, Locaweb ou KingHost) para uma do mesmo
  provedor e para uma do Gmail, ver se a confirmação volta. Sem o recurso
  pronto, isso pede uma ferramenta de linha de comando (`swaks --dsn-notify`)
  ou um botão provisório no Papeo. Quem faz e com quais contas? (Ygor)
- [ ] R3: enviar sem o pedido e avisar depois, ou perguntar antes de
  enviar? Padrão proposto: enviar e avisar (a mensagem não fica presa).
- [ ] R5 entra na primeira entrega, ou primeiro só o pedido (o relatório
  chega como um e-mail comum do servidor, em inglês técnico)?

## Design

Esboço; fecha depois das respostas.

- **Módulos:** `src-tauri/src/mailbox.rs`: `Draft` ganha `delivery: bool`
  (como `receipt`, spec 56); `smtp_deliver` já usa a conexão de baixo nível
  do `lettre` (`SmtpConnection`), e a transação passa de `conn.send` para
  `MAIL` e `RCPT` montados aqui (`Mail::new` e `Rcpt::new` com
  `MailParameter::Other`/`RcptParameter::Other`: `RET=HDRS`, `ENVID` e
  `NOTIFY=SUCCESS,FAILURE,DELAY`), mantendo as duas fases da spec 41 (R11)
  para saber se a mensagem pode ter saído. O `lettre` 0.11 não guarda a
  extensão `DSN` em `ServerInfo`: o anúncio é lido da resposta de um `EHLO`
  feito depois do login. `crates/papeo-core/src/mailbox.rs`: leitura do
  relatório (`message/delivery-status`: `Final-Recipient`, `Action`,
  `Status`) para R5. Interface: `MailComposer.svelte` (a opção ao lado da
  de leitura) e `mail/MailMessage.svelte` (a linha do relatório).
- **Dados persistidos:** a opção precisa sobreviver ao rascunho no servidor
  (um cabeçalho próprio do Papeo, tirado no envio; a spec 56 usa o
  cabeçalho do próprio pedido, que aqui não existe), ao envio agendado e à
  fila de saída (os arquivos guardam o rascunho: campo novo com
  `serde(default)`, sem mudar a versão).
- **Comandos e permissões:** nenhum comando novo; `mail_send` e os que
  guardam rascunho recebem o campo novo.
- **Concorrência:** nada novo; o envio continua fora da thread principal.
- **Segurança e privacidade:** o pedido revela ao servidor de quem recebe
  que o remetente quer o aviso; `ENVID` não leva dado da pessoa (um
  identificador ao acaso). O relatório é mensagem de fora: lido como dado,
  mostrado como texto.
- **Plataformas:** igual nas duas.

## Tarefas

A definir depois das respostas.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1–R6 | proposta; nada implementado | — | — |
