# 16 — Desfazer envio e assinatura

- **Estado:** entregue; emenda de 2026-12-03 (fila cifrada, R14–R17, 0.23.0)
  implementada
- **Versão:** 0.15.0
- **Relacionadas:** 09, 41 (envio agendado), 42 (chave no cofre)

## Problema

No leitor de e-mail (spec 09), "Enviar" sai na hora: um destinatário errado
ou um anexo esquecido não tem volta. E cada mensagem precisa da assinatura
digitada à mão.

## Fora do escopo

- Agendar o envio para mais tarde.
- Assinatura com HTML ou imagem (o leitor envia texto simples).
- Assinatura no webmail (o site tem a dele).

## Requisitos

### Desfazer envio

- **R1.** Onde a espera do envio for maior que zero, quando a pessoa
  enviar, o Papeo deve fechar o editor e só enviar depois da espera,
  mostrando no leitor "Enviando em N s" com o botão "Desfazer".
- **R2.** Quando a pessoa clicar em "Desfazer" durante a espera, o Papeo
  não deve enviar e deve reabrir o editor com o e-mail como estava
  (destinatários, assunto, texto, anexos e a mensagem respondida).
- **R3.** Se o envio falhar depois da espera, então o Papeo deve reabrir o
  editor daquela conta com o e-mail e o erro.
- **R4.** Se o app fechar ou cair durante a espera, então o Papeo não deve
  enviar o e-mail sozinho depois; quando o leitor daquela conta abrir de
  novo, deve reabrir o e-mail no editor com o aviso de que não foi enviado.
- **R5.** O Papeo deve conferir endereços, tamanho do texto e anexos antes
  da espera: erro aparece no editor, sem fechar.
- **R6.** O Papeo deve oferecer a espera em Configurações → E-mail:
  desligada, 5, 10 ou 20 s. Padrão: 5 s.
- **R7.** Enquanto a janela estiver escondida, em outra conta ou o app
  bloqueado, a espera deve continuar e o envio sair no fim dela (o envio já
  foi confirmado).
- **R8.** O Papeo deve guardar o e-mail em espera só no computador, num
  arquivo que só o usuário lê, e apagá-lo quando o envio der certo ou
  quando o e-mail voltar ao editor (desfeito, falha ou sobra). Sobra de
  conta removida, sem o leitor ou com mais de 30 dias é apagada ao abrir.
- **R11.** Se a conta de envio (usuário, servidor ou porta) mudar durante a
  espera, então o Papeo não deve enviar e deve devolver o e-mail ao editor.
- **R14.** Se o servidor de envio já tinha o e-mail e não respondeu (tempo
  esgotado, conexão caída depois do corpo), então o Papeo deve devolvê-lo
  ao editor como "pode ter saído", com o aviso para conferir em Enviados
  antes de mandar de novo, e não como falha comum (revisão 2026-12; o
  envio direto, sem espera, dá o mesmo aviso).

### Assinatura

- **R9.** O Papeo deve guardar uma assinatura de texto por conta de e-mail
  (até 2000 caracteres), editada na configuração do IMAP da conta, no
  botão "Assinatura" do leitor de e-mail e em Configurações → Geral →
  E-mail → Assinaturas (lista das contas com IMAP).
- **R10.** Quando a pessoa começar uma mensagem nova, uma resposta ou um
  encaminhamento, o Papeo deve pôr a assinatura, depois de uma linha
  `-- `, entre o espaço do texto e a mensagem citada. A pessoa pode
  apagá-la antes de enviar.
- **R11.** Ao abrir, a fila deve apagar só sobras com mais de 30 dias ou de conteúdo inválido, nunca por conta (a configuração pode ter vindo dos padrões de recuperação) nem por falha de leitura; as de uma conta saem quando ela sai do IMAP (`outbox::forget`).
- **R13.** Tirar envios da fila (conta removida, dados apagados, "Esqueci o PIN") deve valer também para o que está em voo: o agendamento que grava depois do `forget` não cria arquivo, o envio que sai da espera depois não vai ao SMTP, e o que já estava no SMTP não regrava a marca nem o erro nem devolve o e-mail ao editor. "Esqueci o PIN" apaga a pasta da fila inteira, inclusive arquivos de contas que já não existem, ilegíveis ou pela metade.
- **R12.** A espera é do backend (`mail_send_waiting`, evento `papeo://mail-outbox`): o "Desfazer" aparece em qualquer janela da conta e some quando outra desfaz ou o envio sai.

### Fila cifrada (emenda de 2026-12-03)

- **R14.** O Papeo deve gravar o e-mail em espera cifrado
  (XChaCha20-Poly1305), com uma chave própria guardada no cofre de senhas;
  nenhum destinatário, assunto, corpo ou anexo deve ficar em texto no
  arquivo. Fora da cifra ficam só o id da conta (`svc-…`, gerado pelo app)
  e a hora de criação, ligados ao conteúdo cifrado.
- **R15.** Se o cofre não responder ou não guardar a chave, então o Papeo
  deve seguir com o envio só na memória: a espera e o "Desfazer" valem; só
  a recuperação depois de fechar o app no meio se perde (inclusive o
  "Enviar agora" de um agendado, spec 41, que já saiu da fila agendada).
  O cofre fora do ar nunca apaga nem troca a chave.
- **R16.** Ao abrir, o Papeo deve regravar cifrado cada arquivo da versão
  anterior (em texto) e apagar o original; sem a chave, o arquivo fica
  como está e é regravado na próxima abertura. Arquivo cifrado que não abre
  com a chave atual é apagado (nunca mais abriria). A limpeza de 30 dias e
  a saída de uma conta (`forget`) não dependem do cofre, nem para arquivo
  de outra versão do formato.
- **R17.** "Esqueci o PIN" deve apagar também a chave da fila, da memória e
  do cofre sob o mesmo lock (um pedido de envio no meio não guarda a chave
  apagada).

Limites conhecidos: a troca do arquivo em texto pelo cifrado é por
renomeação, e os blocos antigos podem continuar no disco físico até serem
reaproveitados; o e-mail fica na memória do app em `String` comum durante a
espera.

## Perguntas

- [x] Tempo de espera: ajustável, padrão 5 s (usuário, 2026-11-27).
- [x] App fechado na espera: não envia; o e-mail volta ao editor
  (usuário, 2026-11-27).

## Design

- **Módulos:** `src-tauri/src/outbox.rs` (novo): fila de envios em espera.
  `mail_send_later` confere o e-mail com o mesmo `build` do envio (R5),
  grava `outbox/<id>.json` com `write_private` (R8) e agenda uma tarefa
  que dorme a espera. Quem tirar a entrada do mapa primeiro vence: a
  tarefa (envia com `mailbox::send`) ou `mail_send_cancel` (devolve o
  rascunho). A entrada vai para a fila antes de o arquivo ser gravado (uma
  leitura de sobras nunca a pega no meio). No fim da espera, a conta é
  conferida contra a de quando o envio foi pedido (R11); antes do SMTP o
  arquivo é regravado com `sending: true` e, se isso falhar, não envia.
  Sucesso apaga o arquivo; falha o regrava com o erro e emite
  `papeo://mail-send` com o rascunho (R3). Desfazer também deixa o
  arquivo. Ao abrir, nada é agendado: `mail_unsent` entrega ao leitor da
  conta os guardados que não estão na fila (R4), com o aviso "pode ter sido
  enviado" quando `sending` ficou marcado, e o leitor chama
  `mail_unsent_taken` depois de pôr o e-mail no editor, o que apaga o
  arquivo. Sobras de contas que não existem mais, sem o leitor ou com mais
  de 30 dias são apagadas ao abrir. A conexão do leitor compara a conta sem
  a assinatura (trocar a assinatura não reconecta).
  Interface: `outbox.svelte.ts` (estado global: envios em espera e
  rascunhos devolvidos, por conta, vivo mesmo com o leitor desmontado),
  barra "Enviando em N s · Desfazer" no `MailReader`, assinatura no
  `MailDialog` e no início do texto do `MailComposer`.
- **Dados persistidos:** `Settings.mail_undo_secs` (`u8`, padrão 5;
  `sanitized` aceita 0, 5, 10, 20, outro valor vira 5).
  `MailAccount.signature` (`String`, omitido se vazio; `services.json`
  antigo lê vazio; versão antiga do Papeo ignora o campo). Entra no backup
  junto com a conta; não entra na sincronização (só tarefas).
  `outbox/*.json` em `app_local_data_dir`, fora do backup. Desde a emenda
  R14: `{"v":1,"account":"svc-…","created":N,"sealed":{nonce,data}}`, com
  o `Held` em JSON cifrado pela chave `mail-outbox` do cofre e dados
  associados `papeo/mail-outbox/v1/<id do arquivo>/<conta>/<created>`
  (trocar conta, hora ou nome do arquivo faz a abertura falhar). Arquivo em
  texto da versão anterior ainda é lido e regravado cifrado ao abrir.
- **Comandos e permissões:** `mail_send_later`, `mail_send_cancel`,
  `mail_unsent`, `mail_unsent_taken`, `set_mail_signature` em `COMMANDS` e na capability
  `default` (só a webview `ui`); `api.ts` e `devMock.ts`. `set_preferences`
  ganha `mailUndoSecs`. Evento `papeo://mail-send` só para a `ui`.
- **Concorrência:** a tarefa da espera roda no runtime assíncrono; o envio
  em `spawn_blocking` (como hoje). O mapa da fila tem `Mutex` próprio,
  nunca junto com `AppState::lock()`. `set_mail_signature` só atualiza o
  campo (o vigia compara `Options`, que não inclui a assinatura).
- **Segurança e privacidade:** comandos só para a `ui` (sites `svc-*` não
  alcançam). O arquivo em espera tem o texto e os anexos, cifrados (R14) e
  0600, apagado no fim; nada sai do computador além do envio já pedido. Envio exige
  desbloqueio no pedido; o fim da espera não (R7).
- **Plataformas:** iguais (Windows sem permissão Unix; a pasta é do
  usuário).

## Tarefas

1. [x] `Settings.mail_undo_secs` e `MailAccount.signature` (R6, R9) —
   teste: leitura de arquivo antigo e `sanitized`.
2. [x] `outbox.rs` e comandos (R1–R5, R7, R8) — teste: arquivo da fila
   (gravar, ler, apagar antigos/órfãos).
3. [x] Interface: barra de espera, Desfazer, rascunho devolvido, opção nas
   Configurações (R1–R4, R6).
4. [x] Assinatura no `MailDialog` e no editor (R9, R10).
5. [x] Assinatura também no leitor e nas Configurações (`SignatureDialog.svelte`, R9).

## Verificação da emenda (R14–R17)

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R14 | testes `sealed_file_hides_the_draft`, `sealed_file_is_bound_to_account_and_id` | — | — |
| R15 | teste `no_key_keeps_nothing_on_disk`; `hold` sem chave segue na memória | — | — |
| R16 | testes `prune_migrates_plain_files`, `prune_keeps_plain_without_key`, `prune_drops_old_orphan_and_broken_files`, `forget_reaches_other_versions_and_plain_files` (sem chave) | — | — |
| R17 | teste `forget_all_drops_the_key` (`drop_key`, memória e cofre sob o mesmo lock; a mesma ordem em `scheduled::key_of`/`forget_all`) | — | — |

Revisão crítica independente: sem achado alto ou médio; B1 (chave apagada
podia ficar na memória numa corrida com "Esqueci o PIN", também em
`scheduled.rs`), B2 (evidência do R17) e B3 (arquivo de outra versão não
saía por idade nem por conta) corrigidos; B4 (restos em memória sem
`Zeroizing`) registrado nos limites acima.

## Verificação

Revisão crítica independente: sem achado alto; 2 médios e 5 baixos
corrigidos; re-checagem confirmou os 7 e apontou 1 baixo novo (rascunho
devolvido duas vezes numa corrida), corrigido com o conjunto `inEditor`.

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1–R4, R7, R11 | fila em `outbox.rs` (corrida desfazer × envio sob o mesmo `Mutex`); mock `pnpm dev` (assunto com "falha", `?naoenviado`) | não verificado (envio real) | não verificado |
| R5 | `mailbox::validate` reusa o `build` do envio | não verificado | não verificado |
| R6 | `settings.rs` (padrão 5, valor fora da lista volta a 5) | não verificado | — |
| R8 | testes `file_round_trip_keeps_the_draft` (0600), `prune_drops_old_orphan_and_broken_files`, `ids_are_hex_only` | não verificado | não verificado (sem 0600) |
| R9 | teste `signature_is_cleaned_and_optional`; `SignatureDialog.svelte` (leitor e Configurações → E-mail → Assinaturas); mock | não verificado | — |
| R10 | `MailReader.svelte` (nova, resposta, encaminhar) | não verificado | — |
| R11 | testes `prune_drops_old_orphan_and_broken_files` | ok (teste) | — |
| R12 | `outbox::waiting`, `outbox.svelte.ts` | não verificado no app | — |
| R14 | código: `outbox::fire` usa `mailbox::send_full` e grava a marca `sending` com o erro (`Outcome.maybe_sent`); `outbox.svelte.ts` mostra o aviso; `SendFailure::message` no envio direto | não verificado (precisa de SMTP que cai depois do corpo) | — |
| R13 | testes `forget_all_clears_everything_and_late_writes_are_dropped`, `forget_one_account_keeps_the_others`; autoteste `recovery_case` (envio na espera durante a recuperação) | ok (teste, autoteste) | não verificado |
