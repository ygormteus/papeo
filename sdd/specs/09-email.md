# 09 — E-mail

- **Estado:** entregue (0.8 webmail; 0.12–0.13 IMAP e leitor), retroativa; R19–R21 implementados (conferência no app nativo pendente)
- **Relacionadas:** 02, 07, 12

## Problema

O webmail pesa tanto quanto um mensageiro e não avisa com o site fechado.
Gmail e Outlook não oferecem API de leitura sem auditoria paga.

## Fora do escopo

- API do Gmail ou do Microsoft Graph.
- POP3, Exchange (EWS), calendário e contatos.

## Requisitos

### Webmail

- **R1.** O Papeo deve abrir Gmail, Outlook (pessoal e trabalho/escola) e
  webmails (Roundcube e outros) como contas, com contador de não lidas e o
  assunto aberto para as tarefas.
- **R2.** Quando a pessoa abrir uma tarefa ligada a um e-mail, o Papeo deve
  buscar o assunto no site e abrir o resultado só se houver um único.

### Avisos por IMAP

- **R3.** Onde a conta tiver IMAP configurado, o Papeo deve avisar e-mails
  novos e manter o contador com o site hibernado (IDLE, ou consulta a cada
  2 min sem IDLE).
- **R4.** O Papeo deve aceitar senha (servidor, porta 993 TLS ou 143 com
  STARTTLS obrigatório) ou o login da Microsoft (OAuth com PKCE) no
  Outlook.
- **R5.** O Papeo deve preencher o servidor dos provedores conhecidos pelo
  domínio do endereço.
- **R6.** Se a conexão falhar, então o Papeo deve tentar de novo com espera
  crescente (5 s a 5 min). Com senha recusada, esperar 1 h. Depois de 3
  falhas, reabrir o site se os avisos estavam a cargo do IMAP. Quando o
  perfil ou orçamento permite hibernar o site, a falta de senha também
  deve acionar essa alternativa. Sob demanda não abre em segundo plano
  (spec 12, R12–R14).
- **R7.** O Papeo deve guardar a senha presa a host, porta e usuário, em
  arquivo 0600 (macOS) ou no Gerenciador de Credenciais (Windows).
- **R8.** No Gmail, o contador deve considerar só a aba Principal, salvo a
  opção "Caixa de Entrada inteira".

### Leitor

- **R9.** Onde a conta tiver IMAP, o Papeo deve abri-la num leitor próprio
  (pastas, lista com rolagem infinita, busca, mensagem, anexos, responder,
  responder a todos, encaminhar, arquivar, spam, excluir, estrela). O site
  só abre quando a pessoa pedir.
- **R10.** O Papeo deve mostrar a mensagem num quadro sem scripts, com HTML
  limpo e imagens de fora bloqueadas até "Mostrar imagens".
- **R11.** Se não houver Lixeira, então excluir deve pedir confirmação
  (exclusão definitiva).
- **R12.** O Papeo deve enviar por SMTP (465 TLS ou 587 STARTTLS; senha ou
  XOAUTH2), guardar cópia em Enviados quando o provedor não faz isso e
  marcar a original como respondida.
- **R13.** O rascunho deve pertencer à conta em que foi começado.
- **R14.** Conta no leitor do Papeo não aparece como "hibernada" nem
  apagada na barra lateral e no Início (não há página a carregar): o
  estado vem do IMAP (conectando, sem conexão, senha recusada ou o número
  de não lidas). Conta pelo site com avisos por IMAP mostra o número do
  servidor mesmo com o site hibernado.
- **R15.** Toda ação por UID (abrir, adiantar, marcar, mover, excluir, desfazer mover, salvar ou ver anexo, próxima leva, abrir rascunho, apagar rascunho substituído, marcar como respondida) deve levar a geração (UIDVALIDITY) da lista ou mensagem de onde veio — de cada janela e de cada lista, nunca um valor global — e o backend deve conferi-la com a da pasta (abrindo-a de novo nas ações que mudam algo). Se mudou, ou se a lista não tinha geração (guardada no disco antes do campo) e o servidor informa uma, então nada é feito: o erro `papeo-stale:` faz a tela esquecer a lista, as mensagens guardadas (memória e disco) e a seleção daquela pasta e recarregar, sem repetir a ação. Desfazer mover usa a geração do destino (COPYUID); a última mensagem baixada em memória só vale para a mesma pasta, UID e geração; rascunho guardado sem geração não marca a original como respondida nem apaga o rascunho substituído. Uma lista nova de outra geração (atualização silenciosa) esvazia a seleção e fecha a mensagem aberta (ou a abertura em curso); ações sobre a mensagem aberta levam a geração dela, as da seleção e das linhas a da lista, e a lista só é mexida na tela se for da mesma geração.
- **R16.** O token da Microsoft deve vencer também pelo relógio de parede (repouso); recusa do AUTH no SMTP (535) com token guardado esquece o token, renova e tenta uma vez (antes da mensagem, sem duplicar).
- **R17.** O leitor deve descartar a conexão IMAP depois de uma resposta inesperada só se um NOOP falhar.
- **R18.** Sair da conta, tirar o IMAP ou apagar os dados deve apagar também os envios na espera e os guardados da conta; falha ao apagar é avisada.

- **R19.** (novo) Quando a pessoa responder a uma mensagem que ela mesma
  enviou (remetente é o endereço da conta ou um dos outros endereços dela),
  o Papeo deve pôr em "Para" quem recebeu a original, não ela; "Responder a
  todos" leva em cópia quem estava em cópia. Enviada só com cópias, a
  resposta vai para elas. Mensagem enviada só para si mesma continua indo
  para ela.
- **R20.** (novo) O Papeo deve deixar a pessoa informar outros endereços
  dela naquela conta (apelido, endereço antigo; até 20), e "Responder a
  todos" não deve incluir o endereço da conta nem esses, em maiúsculas ou
  minúsculas.
- **R21.** (novo) "Responder a todos" não deve repetir um endereço: quem
  já está em "Para" não entra em cópia e cada endereço entra uma vez, sem
  diferenciar maiúsculas de minúsculas.

Relato (0.22.1): "boto responder a todos e ele vem pra mim de novo". O
endereço de um grupo de que a pessoa faz parte continua em cópia (é assim em
qualquer programa de e-mail), a não ser que ela o informe como dela (R20).

## Design

Responder (R19–R21): `src/lib/mail/recipients.ts` (`replyRecipients`, puro),
usado por `mail/compose.ts`; `MailAccount.aliases` (`normalize_aliases`,
ausente lê vazio, entra no backup e na sincronização com a conta), comando
`set_mail_aliases` (capability `default`, `api.ts`, `devMock.ts`),
`MailAliasesDialog.svelte` ("Meus endereços" na barra de pastas).

`papeo_core::mail` (cliente IMAP, `MailAccount`, provedores, SMTP derivado),
`papeo_core::mailbox` (leitor, `MessageView`), `mail.rs` (vigia),
`mailbox.rs` (leitor e envio), `microsoft.rs`, `secrets.rs`,
`MailReader.svelte`, `MailComposer.svelte`, `MailDialog.svelte`. Shim:
contador e assunto por site (spec 14).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `email-shim.test.mjs` | parcial | não verificado |
| R3, R6 | servidor IMAP falso nos testes do núcleo | Outlook e Hostinger reais | não verificado |
| R6, economia | `mail_fallback_only_sleeps_when_reader_can_notify` | não verificado | política local, sem servidor real |
| R4 (STARTTLS) | testes (sem rebaixamento) | não verificado (servidor real) | — |
| R9–R12 | testes do leitor e do envio; Hostinger real (ler, enviar, Enviados) | ok | não verificado |
| R12 (Outlook `SMTP.Send`), Gmail com senha de app | — | não verificado | não verificado |
| R15 | testes `generation_must_match_the_list`, `action_from_an_old_generation_is_not_sent` (servidor IMAP local: SELECT com outra UIDVALIDITY, nenhum STORE sai), `uid_validity_is_read_from_select`, `reads_copied_uids` (geração do destino); mock com `papeoMockRecreate` (ver handoff) | não verificado (pasta recriada em servidor real) | — |
| R16–R18 | leitura do código; clippy | não verificado (Outlook real) | não verificado |
| R19–R21 | `tests/mail-reply.test.mjs` (recebida, enviada por mim, só com cópias, só para mim, Reply-To, apelido, repetidos); teste `aliases_are_cleaned_and_optional` (núcleo) | não verificado no app | não verificado no app |
