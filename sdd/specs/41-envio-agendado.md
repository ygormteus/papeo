# 41 — Envio agendado de e-mail

- **Estado:** implementada (conferência no app nativo pendente)
- **Versão:** 0.23.0
- **Relacionadas:** 09 (leitor), 16 (desfazer envio), 18 (rascunhos no
  servidor), 28 (deixou o envio agendado de fora), 38 (vários rascunhos),
  05 (bloqueio)

## Problema

No leitor de e-mail (spec 09), "Enviar" sai na hora (ou depois da espera
curta da spec 16). Quem escreve à noite e quer que a mensagem chegue às 8h
do dia seguinte precisa guardar o rascunho e lembrar de enviar. O IMAP não
tem "enviar depois": só o próprio Papeo pode cumprir a hora, e por isso o
app precisa estar aberto (motivo de a spec 28 ter deixado isto de fora).

## Fora do escopo

- Enviar com o app fechado ou o computador desligado (não há servidor do
  Papeo; o aviso fica claro na tela).
- Agendar pelo webmail (o site tem o dele) ou em conta sem IMAP.
- Envio recorrente ou lembrete "se ninguém responder".
- Sincronizar a fila entre computadores.

## Requisitos

### Agendar

- **R1.** Onde a conta tiver IMAP, o editor deve oferecer "Agendar envio"
  ao lado de "Enviar", com atalhos (hoje à noite, amanhã 8h, segunda 8h) e
  data e hora livres, no fuso do computador.
- **R2.** Se a hora escolhida for menos de 1 minuto à frente ou mais de 365
  dias à frente, então o Papeo deve recusar no editor, sem fechá-lo.
- **R3.** Quando a pessoa agendar, o Papeo deve conferir o e-mail como o
  envio confere (endereços, tamanho, anexos), guardar o e-mail na fila
  local e fechar o editor mostrando "Agendado para <dia e hora>".
- **R4.** O agendamento não deve usar a espera para desfazer da spec 16: a
  espera vale só no instante do envio imediato.
- **R5.** O Papeo deve aceitar até 20 agendados por conta; no limite, deve
  avisar no editor e não agendar.

### Cumprir a hora

- **R6.** Enquanto o app estiver aberto (bloqueado ou não, janela escondida
  ou não), o Papeo deve enviar cada agendado cuja hora chegou, com
  precisão de até 15 s (laço de manutenção).
- **R7.** Quando o app abrir ou voltar do repouso e houver agendado
  vencido há **até** 30 minutos, o Papeo deve enviá-lo e avisar
  "Enviado com atraso (era para <hora>)".
- **R8.** Quando o app abrir ou voltar do repouso e houver agendado vencido
  há **mais** de 30 minutos, o Papeo não deve enviá-lo; deve marcá-lo
  "Atrasado" e avisar, com as opções "Enviar agora", "Editar" e
  "Cancelar".
- **R9.** Quando a hora chegar com o computador sem rede, o Papeo deve
  esperar a rede voltar e tratar o e-mail pelas regras R7 e R8, contando o
  atraso desde a hora marcada.
- **R10.** Antes de abrir o SMTP, o Papeo deve gravar na fila a marca
  "enviando". Se o app fechar com a marca, o Papeo não deve reenviar: o
  e-mail aparece como "Pode ter sido enviado. Confira em Enviados" com
  "Enviar de novo" e "Cancelar" (mesma lógica de `sending` da spec 16).
- **R11.** Se o envio falhar, então o Papeo deve manter o e-mail na fila
  como "Falhou" com o erro, avisar por notificação do sistema e não tentar
  de novo sozinho. Se a falha deixar dúvida se a mensagem saiu (o SMTP não
  respondeu: tempo esgotado ou conexão caída depois de começar, possivelmente
  depois do `DATA`), então o Papeo deve marcar "Pode ter sido enviado.
  Confira em Enviados" (como R10) e pedir um segundo clique antes de
  "Enviar de novo" (revisão do PR #17, M5).
- **R12.** Se a conta de envio (usuário, servidor ou porta) mudar depois do
  agendamento, então o Papeo não deve enviar e deve marcar o item "Conta
  mudou", para a pessoa editar (como a spec 16 R11).
- **R13.** Se o e-mail sair, então o Papeo deve apagá-lo da fila, guardar
  cópia em Enviados e apagar o rascunho do servidor, exatamente como o
  envio imediato (spec 09 R12, spec 18 R5).

### Lista, editar, cancelar

- **R14.** O leitor deve ter a pasta virtual "Agendados" (por conta) com
  assunto, destinatário, hora e estado de cada item, ordenada pela hora.
  Ela aparece só com itens na fila.
- **R15.** "Cancelar" deve tirar o item da fila e apagar o arquivo, depois
  de confirmação.
- **R16.** "Editar" deve tirar o item da fila e abri-lo no editor (aba ou
  janela, conforme `mailCompose`, spec 38) com texto, anexos e o mesmo
  `draftToken`; agendar de novo põe um item novo, sem criar segundo
  rascunho no servidor.
- **R17.** "Enviar agora" deve passar o item pela mesma espera para desfazer
  de um envio comum (spec 16), se ela estiver ligada. Até a aceitação,
  uma cópia cifrada preserva o item. Sem chave para cifrar a cópia de
  destino, a fila recusa a passagem. Uma recusa restaura o agendamento se
  a conta ainda o retiver. Se o app fechar durante a transição, a cópia
  remanescente exige revisão antes de reenviar (spec 62).
- **R18.** Se o app fechar com o editor aberto de um item em edição, então
  o texto vai para o rascunho no servidor (spec 18) e o item não volta
  sozinho à fila.

### Bloqueio e privacidade

- **R19.** Com o app bloqueado, o envio já confirmado deve sair na hora
  marcada (como o fim da espera da spec 16 R7), mas a pasta "Agendados" e
  todos os comandos de lista, edição e cancelamento devem recusar até o
  desbloqueio.
- **R20.** Quando a conta sair do IMAP, os dados forem apagados ou a pessoa
  usar "Esqueci o PIN", o Papeo deve apagar os agendados da conta (todos,
  no segundo caso), e um item em voo não deve gravar nem enviar depois
  (como a spec 16 R13).
- **R21.** O arquivo do agendado deve ser cifrado (como a spec 42: chave
  aleatória no cofre de senhas), ter permissão só do usuário, ficar fora do
  backup e da sincronização e ser apagado no envio ou no cancelamento.
  Arquivo da primeira versão, em texto, deve ser lido e regravado cifrado
  (revisão do PR #17, baixo (a)).
- **R22.** O Papeo deve mostrar o aviso "O Papeo precisa estar aberto na
  hora" ao agendar, e o item "Agendados" deve mostrar um selo de
  atenção se o app não estiver configurado para abrir com o sistema (a
  confirmar se há essa opção).

## Perguntas

Respondidas pelo Ygor em 2026-12-02: valem as recomendações, salvo
decisão anotada no item.

- [x] Tolerância de atraso (R7/R8): 30 min. Recomendado: 30 min fixos; menos
  que isso ainda faz sentido para quem agenda "8h"; mais vira surpresa.
  Tornar ajustável só se houver pedido.
- [x] O rascunho no servidor permanece enquanto o item está agendado?
  Recomendado: sim (cópia de segurança e visível no celular), com o risco
  de enviar à mão pelo celular e duplicar; o aviso do R22 cobre isso.
- [x] Limite de agendados por conta (R5). Recomendado: 20.
- [x] Atrasado além da tolerância (R8): perguntar ou enviar mesmo assim?
  Recomendado: perguntar (e-mail velho pode estar errado).
- [x] Em vez de fila local, só um rascunho no servidor com a hora? Não
  serve: o servidor não envia. Recomendado: fila local, rascunho como
  cópia.
- [x] Mostrar "Agendados" como pasta ou como barra, como o "Enviando em N s"?
  Recomendado: pasta virtual, e a barra só avisa os que vencem em menos de
  1 h.
- [x] Notificar quando o envio sair? Recomendado: só em atraso e falha (o
  envio normal não incomoda).

## Design

- **Módulos:** novo `src-tauri/src/scheduled.rs`, irmão de
  `src-tauri/src/outbox.rs` (não estende a fila da spec 16, cuja regra é
  nunca enviar sobra). Reaproveita `outbox::new_id`, `outbox::valid_id`,
  `secrets::write_private` e `mailbox::validate`/`mailbox::send`
  (`src-tauri/src/mailbox.rs`). `scheduled::tick(&app)` entra no laço de
  manutenção em `src-tauri/src/lib.rs`, junto de `organizer::tick`
  (`woke`/`just_slept` já existem ali). Espera da rede: reaproveitar a
  checagem de `reachable` de `lib.rs` (a confirmar se serve para SMTP, pois
  hoje olha o host do site). Interface: `MailComposer.svelte` (botão e
  `send`, hoje com `queueSend`/`mailSend`), `MailReader.svelte` (pasta
  "Agendados"), estado novo em `src/lib/outbox.svelte.ts` ou arquivo
  irmão. Reuso de horários: `quickTimes`/`laterTimes`/`fromInputs` de
  `src/lib/tasks.ts`.
- **Dados persistidos:** `scheduled/<id>.json` em `app_local_data_dir`
  (ao lado de `outbox/`), cifrado com XChaCha20-Poly1305
  (`papeo_core::sync::seal`, dados associados `papeo/mail-scheduled/v1`)
  pela chave `mail-scheduled` do cofre de senhas (`vault_key.rs`, a mesma
  regra da spec 42: só cria a chave quando não existe; cofre sem resposta
  adia a leitura da pasta para a próxima passada do laço, sem apagar
  nada). Dentro, o JSON com `account`, `from` (usuário, servidor e
  porta), `draft` (`mailbox::Draft`, com `draft_token`/`replaces`), `at`
  (segundos Unix UTC), `created`, `sending` e `error`, todos com
  `#[serde(default)]` onde opcionais. Arquivo em texto da primeira versão
  é lido e regravado cifrado ao abrir; versão antiga do Papeo não abre o
  cifrado (ignora). "Esqueci o PIN" apaga a pasta e a chave. Fora do
  backup e da sincronização.
  Sobra de conta removida é apagada ao abrir; sobra de agendado nunca é
  apagada por idade.
- **Comandos e permissões:** `mail_schedule`, `mail_scheduled`,
  `mail_schedule_cancel`, `mail_schedule_edit`, `mail_schedule_now` em
  `COMMANDS` (`src-tauri/build.rs`) e na capability `default` (só `ui`,
  nunca `svc-*`), com `ensure_unlocked` em todos como em
  `src-tauri/src/commands.rs`; `api.ts` e `devMock.ts`; evento
  `papeo://mail-scheduled` para a `ui` e janelas do leitor (como
  `papeo://mail-outbox`). Atualizar `sdd/arquitetura.md` (§6, §7.1, §7.2).
- **Concorrência:** mapa/estado da fila com `Mutex` próprio, nunca junto de
  `AppState::lock()`; envio em `spawn_blocking` como `mailbox::send`;
  nenhum acesso a webview, bandeja ou menu na tarefa. Quem tirar o item do
  mapa primeiro vence (tick × cancelar × editar), e `forget` deve valer
  para o que está em voo (padrão de `forgets` em `outbox.rs`). Mudança em
  `lock.rs` (`forget_all`, perto da chamada de `outbox::forget_all`) e
  `mailbox::forget`.
- **Segurança e privacidade:** o arquivo guarda texto e anexos cifrados em
  disco até o envio (0600; no Windows sem permissão Unix, como `outbox/`). Sites
  remotos não alcançam os comandos. Nada sai do computador além do envio
  pedido. Id só no formato `valid_id` (vira nome de arquivo).
- **i18n:** frases novas em `src/lib/i18n/en/mail.ts` e, para avisos do
  backend, `crates/papeo-core/src/i18n/en_app.rs`.
- **Plataformas:** iguais. Computador em repouso não envia (R7–R9 tratam o
  retorno); relógio de parede muda com fuso/horário de verão: `at` é UTC.

- **Notas da implementação (2026-12-02):**
  - As regras puras (hora aceita, limite, o que fazer com o vencido e a
    marca que sobrou) ficaram em `crates/papeo-core/src/mail_schedule.rs`,
    para os testes rodarem no gate `cargo test -p papeo-core`; o
    `scheduled.rs` guarda, envia e esquece.
  - "Sem rede" (R9) é o SMTP da conta não aceitar conexão TCP em 3 s (o
    `reachable` de `lib.rs` olha o site, não o SMTP); o item continua
    esperando e o atraso conta desde a hora marcada.
  - O aviso de "saiu com atraso" (R7) vale para atraso acima de 2 min, para
    não avisar o atraso normal do laço de 15 s.
  - A barra de "vence em menos de 1 h" (sugestão nas Perguntas) não foi
    feita: a pasta "Agendados" já mostra a hora e o estado.
  - R22: o Papeo tem a opção "abrir com o sistema" (`Snapshot.autostart`);
    sem ela, a pasta "Agendados" ganha o selo de atenção e o aviso.
- **Revisão do PR #17 (2026-12-02):**
  - M5: `mailbox::send_checked` devolve `SendFailure { text, unsure }`;
    `unsure` é erro do lettre sem código do servidor e que não é do
    cliente (`mail_schedule::smtp_unsure`): tempo esgotado, E/S, TLS ou
    resposta ilegível. Conexão recusada antes de começar também cai aqui,
    mas o laço só envia depois de `online` (TCP no SMTP) responder.
  - 2026-12-04 (autoteste do e-mail): `online` só tentava o primeiro
    endereço do servidor; com IPv6 quebrado (o primeiro costuma ser o IPv6)
    o item esperava a rede para sempre. Passou a tentar todos, como o envio.
  - 2026-12-04 (servidor SMTP falso): a conexão recusada, a queda na
    saudação, a falha de TLS e a do login também viravam `maybeSent`, embora
    nada tivesse saído. O envio passou a usar `SmtpConnection` do lettre em
    duas fases (`mailbox::smtp_deliver`): falha ao conectar, no TLS ou no
    login é "Falhou"; só a falha sem código de resposta dentro da transação
    (`MAIL`, `RCPT`, `DATA`, corpo) é `maybeSent`. Queda no `MAIL` também
    conta como dúvida (conservador: a transação já começou). A leitura de
    "recusou o login" (535 ou "auth" no texto, que no envio pela Microsoft
    descarta o token guardado e tenta de novo) só vale antes da transação:
    um 5xx depois do corpo é recusa da mensagem.
    `after_failure` dá `maybeSent`; o aviso diz para conferir em Enviados e
    "Enviar de novo" pede o segundo clique ("Pode ter saído. Clique de novo
    para enviar mesmo assim").
  - Baixo (a): fila cifrada (Design acima). Baixo (h): `forget` de uma
    conta apaga só os arquivos dela (do mapa e os que abrem com o `account`
    dela) e as sobras `<id>.tmp-papeo` desses ids; as de outras contas
    ficam para a limpeza ao abrir.
  - Re-checagem L3: `forget` tenta a chave (sem criar) antes de varrer, para
    achar os cifrados da conta com a fila ainda não lida; `ensure_loaded`
    descarta a leitura se um `forget` passou no meio e não traz de volta
    itens de conta removida ou sem IMAP. Testes (2026-12-06, leitura em
    `load_queue`): `forget_during_load_discards_the_read` (falha sem a
    guarda dos `forgets`) e `load_skips_accounts_without_imap`; a chave
    tentada pelo `forget` segue sem teste automático (depende do cofre).

## Tarefas

1. [x] Núcleo da fila: gravar, ler, marcar `sending`, apagar, regras de
   atraso (R7, R8, R10, R21) — teste: `scheduled_due_rules` (puro, com
   relógio injetado) e `scheduled_file_round_trip_is_private`.
2. [x] `scheduled.rs` com `tick`, envio, falha e conta mudada (R6, R9,
   R11–R13) — teste: servidor SMTP falso em `mailbox::smtp_tests` (R11);
   conta mudada não envia.
3. [x] `forget`/`forget_all` e bloqueio (R19, R20) — teste:
   `forget_all_drops_scheduled_and_late_writes`; comandos recusam bloqueado.
4. [x] Comandos, ACL, `api.ts`, `devMock.ts` (R3, R5, R14–R17) — teste:
   validação de limites (R2, R5) e `pnpm check`.
5. [x] Interface: botão "Agendar", seletor, pasta "Agendados", avisos
   (R1, R8, R14–R18, R22) — teste: navegador com `pnpm dev` (`?demo`),
   claro/escuro, 390×844 e 1280×800.
6. [x] Catálogo en e arquitetura (i18n, §6/§7) — teste: teste de chaves de
   catálogo existente.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | Botão "Agendar envio" no editor com atalhos (hoje 20h, amanhã 8h, segunda 8h) e data/hora livres (`MailComposer.svelte`, `scheduleTimes`); `tests/mail-schedule.test.mjs`; navegador `?demo` | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R2 | `scheduled_due_rules` (núcleo: `check_time`) e `tests/mail-schedule.test.mjs` (`badTime`); o editor mostra o aviso e não fecha | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R3 | `scheduled::schedule` chama `mailbox::validate` e grava; navegador: o editor fechou com "Agendado para …" | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R4 | `schedule` não passa por `outbox::hold` (sem espera) | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R5 | Limite `LIMIT` = 20 conferido sob o lock da fila em `scheduled::schedule`; mock igual | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R6 | `scheduled::tick` no laço de 15 s (`lib.rs`), sem conferir o bloqueio; `scheduled_due_rules` (envia na hora); não verificado no app nativo | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R7 | `scheduled_due_rules` (até 30 min envia; aviso acima de 2 min); não verificado no app nativo | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R8 | `scheduled_due_rules` (mais de 30 min: `MarkLate`), aviso do sistema e as opções na pasta; navegador `?demo` (item "Atrasado" com Enviar agora/Editar/Cancelar) | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R9 | `online` (TCP no SMTP, todos os endereços) antes do envio; sem rede o item espera e R7/R8 decidem pelo atraso; Autoteste: `localhost` com `::1` primeiro e SMTP só no IPv4 envia; não verificado no app nativo | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R10 | `scheduled_file_round_trip_is_private` (marca `sending` vira `maybeSent` ao abrir) e `scheduled_due_rules` (`on_load`); "Enviar de novo" (segundo clique) e "Cancelar" na pasta; navegador `?demo` (item "Nota fiscal de novembro": o primeiro Enter só arma "It may have gone out. Click again to send anyway", o segundo passa pela espera para desfazer; 1280×800 escuro) | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R11 | `send_one`: falha grava "Falhou" com o erro e avisa; `due` não reenvia (`scheduled_due_rules`); erro sem resposta do SMTP vira `maybeSent` (`ambiguous_smtp_error_is_maybe_sent`); servidor SMTP falso (`mailbox::smtp_tests`): cai ou fica mudo depois do corpo → `maybeSent` (`no_answer_after_the_body_is_unsure`, `unsure_becomes_maybe_sent_and_the_rest_failed`); queda na saudação e 535 no login → "Falhou" (`failures_before_the_transaction_are_never_unsure`); 550 no RCPT, 451 e 550 citando autenticação depois do corpo → "Falhou" (`server_answers_are_definite`) | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R12 | `send_one` compara `fingerprint` com `from` e marca `accountChanged`; `scheduled_due_rules` (não anda sozinho) | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R13 | Envio por `mailbox::send` (Enviados e rascunho do servidor como o imediato) e o item sai da fila e do disco | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R14 | Pasta virtual "Agendados" (`MailScheduled.svelte`), só com itens, pela hora; navegador `?demo` | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R15 | Cancelar com segundo clique e `scheduled::cancel` apaga o arquivo | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R16 | `mail_schedule_edit` devolve o e-mail com o `draftToken`; o editor abre em aba (ou janela pelo `openEditor`); navegador: editar e agendar de novo deixou 2 itens, sem duplicar | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R17 | `mail_schedule_now` passa por `outbox::hold_scheduled`; navegador: "Enviar agora" mostrou a barra "Enviando … Desfazer" | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R18 | Editar tira o item da fila; o editor salva no servidor como qualquer rascunho (spec 18); nada volta sozinho | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R19 | Todos os comandos `mail_schedule*` chamam `ensure_unlocked`; `tick` roda bloqueado | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R20 | `forget_all_drops_scheduled_and_late_writes` (uma conta não apaga sobras de outra); `forget_during_load_discards_the_read` e `load_skips_accounts_without_imap` (L3); `scheduled::forget` em `mail::forget` e `forget_all` (pasta e chave) em `lock::wipes` | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R21 | `scheduled_file_round_trip_is_private` (cifrado: nada do e-mail no disco; outra chave não abre; 0600 no Unix), `plain_scheduled_file_is_migrated`, `vault_error_never_creates_a_key`; fora do backup/sincronização (pasta própria em `app_local_data_dir`) | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
| R22 | Aviso no seletor do editor e na pasta; selo quando `autostart` está desligado ou algum item precisa da pessoa; navegador `?demo` | não verificado | testes do núcleo, `cargo test -p papeo --lib` e Node no Windows; app nativo não verificado |
