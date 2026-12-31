# 69 — Responder convites de reunião

- **Estado:** implementada (pedido do usuário, 2026-12-30)
- **Versão:** 0.33.0
- **Relacionadas:** 09, 56 (confirmação de leitura), 62

## Problema

O Papeo mostra o convite, mas para aceitar é preciso abrir o site do e-mail.

## Fora do escopo

- Agenda: aceitar não grava o evento em nenhum calendário.
- Propor outro horário ou mandar comentário.
- Criar convites.

## Requisitos

- **R1.** Se o convite pede resposta e um endereço da pessoa está entre os convidados, então a mensagem deve ter **Aceitar**, **Talvez** e **Recusar**.
- **R2.** Só com o clique, o Papeo deve mandar a resposta padrão (iTIP `REPLY`) ao organizador, pelo endereço convidado.
- **R3.** O que vale é a mensagem lida de novo no servidor, não o que a tela mostrava.
- **R4.** Se o envio falhar, então o Papeo deve dizer; se ficar em dúvida, deve avisar que pode ter saído.
- **R5.** O Papeo deve dizer que o evento não entra na agenda sozinho.
- **R6.** Convite cancelado, sem organizador ou em nome de outra pessoa não tem botões.

## Design

- **Módulos:** `papeo_core::invitation` (`reply`), `src-tauri/src/mailbox.rs` (`invitation_reply`), `MailMessage.svelte`.
- **Comandos e permissões:** `mail_invitation_reply` na capability `default`, com a mesma permissão de envio da confirmação de leitura.
- **Segurança e privacidade:** a resposta diz ao organizador que a pessoa leu; por isso só sai com o clique e mostra o endereço. As linhas copiadas do convite perdem controles e têm teto; do bloco de fuso só passa o que descreve um fuso, senão o convite levaria outro evento na resposta. Envio em dúvida não fica como respondido.

## Tarefas

1. [x] Núcleo com testes (R1, R2, R6).
2. [x] Comando e tela (R1–R6).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R6 | `answers_as_the_invited_address`, `no_answer_when_it_does_not_apply`, `a_time_zone_never_smuggles_another_event`; mock | não verificado | não verificado |
| R2 | caso `mail_invitation_case` do Autoteste. Agenda real do organizador: não verificado | não verificado | não verificado |
| R3 | caso `mail_invitation_case` (só o pedido pelo UID); troca da mensagem: só leitura do código | não verificado | não verificado |
| R4 | mock com `?convitefalha` e `?convitetalvez` | não verificado | não verificado |
| R5 | mock (texto sob os botões) | não verificado | não verificado |
