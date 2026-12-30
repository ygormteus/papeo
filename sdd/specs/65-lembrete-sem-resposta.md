# 65 — Lembrar se ninguém responder

- **Estado:** implementada; conferência com contas reais e no app nativo
  pendente (pedido do usuário, 2026-12-30)
- **Versão:** 0.32.0
- **Relacionadas:** 16 (desfazer envio), 18 (rascunhos), 41 (agendar), 62
  (central e pendências), 64 (Mais opções)

## Problema

Quem envia um e-mail que precisa de resposta tem de lembrar de cobrar. Dá
para criar uma pendência na mão depois, mas é preciso achar o e-mail em
Enviados, e ela não percebe quando a resposta chega.

## Fora do escopo

- Cobrar a pessoa sozinho (nenhum e-mail é enviado pelo lembrete).
- Acompanhar resposta por outro canal ou para outra conta.
- Procurar a resposta em todas as pastas (ver R6).

## Requisitos

- **R1.** Em **Mais opções**, a pessoa deve poder escolher "Lembrar se ninguém
  responder" em 1, 2, 3, 5, 7 ou 14 dias. Começa desligado em cada e-mail.
- **R2.** Quando o e-mail sair, o Papeo deve criar na central a pendência
  **Aguardando retorno**, ligada à cópia em Enviados, com prazo contado do
  envio de verdade (também no agendado e depois da espera para desfazer).
- **R3.** A escolha deve continuar no rascunho, no desfazer, no agendado e ao
  passar para a janela separada, e não vai na mensagem enviada.
- **R4.** Quando chegar uma resposta de outra pessoa à mensagem, o Papeo deve
  concluir a pendência sozinho. Resposta automática, relatório de entrega ou
  de leitura e mensagem da própria pessoa não contam.
- **R5.** O Papeo deve procurar a resposta quando chega e-mail novo, a cada
  10 minutos e antes do prazo. Sem lembrete aberto, não consulta o servidor.
- **R6.** A procura cobre a Caixa de Entrada e a pasta de arquivo (no Gmail,
  Todos os e-mails). Se a resposta foi movida para outra pasta antes disso,
  então a pendência vence normalmente.
- **R7.** Se a pessoa mudar o estado da pendência, então o Papeo não deve
  mexer mais nela, nem se ela voltar a aguardar.
- **R8.** Se a cópia em Enviados não for achada, então o Papeo deve criar a
  pendência sem o link da mensagem e avisar que a resposta não será
  reconhecida sozinha. Se nem isso for possível, deve avisar que o lembrete
  não foi criado. O envio nunca falha por causa do lembrete.
- **R9.** O lembrete deve funcionar com o app bloqueado ou a conta fora do
  modo atual, sem mostrar nada dela na tela.

## Design

- **Módulos:** `papeo_core::communication` (montar e concluir o registro),
  `papeo_core::mailbox::Reader` (`find_sent`, `answered`),
  `src-tauri/src/reminders.rs` (depois do envio e procura periódica),
  `communication::automatic` (grava conferindo só a identidade da conta).
- **Dados persistidos:** `Draft.remind_days` (`serde(default)`), cabeçalho
  `X-Papeo-Remind` só no rascunho. A pendência é um `Follow` comum com chave
  `auto-…`: o formato do quadro não muda, e versões antigas o leem.
- **Comandos e permissões:** nenhum comando novo.
- **Concorrência:** depois do envio e a procura rodam em thread própria, uma
  procura por vez, com a conexão de leitura só se estiver livre e solta entre
  um lembrete e outro. Nada segura
  `AppState::lock()` durante rede ou disco.
- **Segurança e privacidade:** o `Message-ID` próprio usa o domínio da conta e
  um número aleatório. Nada novo sai para a rede além da busca no servidor da
  própria conta.
- **Falhas:** cada conta tem a sua espera. Conexão ocupada: 1 minuto. Sem
  rede: de 1 minuto a 1 hora, dobrando. Login recusado: 1 hora.
- **Limites:** o Papeo para de procurar 30 dias depois do vencimento e
  confere até 100 lembretes por conta em cada procura (os de prazo mais novo).
  Mensagem automática é reconhecida pelos cabeçalhos, por remetente do tipo
  `no-reply` e pelo começo do assunto.
- **Limitação aceita:** fechar o Papeo nos segundos entre o envio e a criação
  da pendência perde o lembrete.

## Tarefas

1. [x] Núcleo: registro, `find_sent`, `answered` — testes com `fake_imap`.
2. [x] Envio, rascunho e procura (R2–R9).
3. [x] Interface (R1, R3).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | mock no navegador (a escolha, o aviso acima do rodapé e o envio com `remindDays`) | não verificado | não verificado |
| R2, R8 | `sent_copy_is_found_by_id_or_by_the_only_match` (servidor IMAP falso). A criação depois do envio e os avisos: só leitura do código | não verificado | não verificado |
| R3 | `reminder_choice_stays_in_the_draft_only` (só no Autoteste); mock (rascunho reaberto com a escolha) | não verificado | não verificado |
| R4, R6 | `only_a_real_reply_answers_the_reminder` (servidor IMAP falso, comum e do Gmail). Servidor real: não verificado | não verificado | não verificado |
| R5 | `search_runs_on_schedule_and_right_before_the_due_date`, `failures_slow_the_search_down` (só rodam no Autoteste do GitHub; aqui, só compilados) | não verificado | não verificado |
| R7 | `reminder_closes_only_while_it_waits` (inclui a pendência reaberta pela pessoa) | não verificado | não verificado |
| R9 | só leitura do código | não verificado | não verificado |
