# 71 — Regras para e-mails novos

- **Estado:** implementada (pedido do usuário, 2026-12-30)
- **Versão:** 0.33.0
- **Relacionadas:** 09, 25 (pastas), 65

## Problema

Avisos e boletins se misturam ao que importa, e separar é trabalho manual.

## Fora do escopo

- Excluir, encaminhar ou responder sozinho.
- Regras no servidor (Sieve): só funcionam com o Papeo aberto.
- Condições com "ou" e expressões.

## Requisitos

- **R1.** A pessoa deve poder criar regras por conta: remetente, destinatário e/ou assunto contém um texto (todas as condições preenchidas valem juntas) e as ações mover para uma pasta, marcar como lida e/ou com estrela.
- **R2.** Quando chegar e-mail novo na Caixa de Entrada, o Papeo deve aplicar a primeira regra que bater, na ordem da lista.
- **R3.** Uma regra nova não deve mexer nos e-mails antigos sozinha. **Aplicar agora** a usa na Caixa de Entrada inteira, com confirmação.
- **R4.** E-mails que chegaram com o Papeo fechado devem passar pelas regras ao abrir.
- **R5.** Se a pasta de destino não existir, então a mensagem fica onde está e o Papeo avisa.
- **R6.** Queda de rede no meio não pode pular mensagens nem repetir ações com efeito.
- **R7.** As regras continuam com o app bloqueado, sem mostrar nada na tela.

## Design

- **Módulos:** `papeo_core::mail_rules`, `Reader::rules_after`, `rules_find` e `rules_on`, `src-tauri/src/mail_rules.rs`, `MailRulesDialog.svelte`.
- **Dados persistidos:** `MailAccount.rules` (`serde(default)`, vai no backup como os outros dados da conta). `mail-rules.json`: último UID visto por conta; sem ele, começa do e-mail mais novo.
- **Comandos e permissões:** `set_mail_rules` e `mail_apply_rules` na capability `default`.
- **Concorrência:** uma rodada por vez em thread própria, com a conexão de leitura só se livre; nada segura `AppState::lock()` na rede.
- **Falhas:** a rodada só avança depois de agir. Sem rede: de 2 minutos a 1 hora, dobrando. Login recusado: 1 hora, ou quando o vigia da conta conseguir entrar. Sem pasta de destino, ou com ela recusada, a mensagem não é marcada; recusa que pode ser passageira é repetida até 5 vezes (cerca de 1 hora), sem contar quedas de rede; se a cópia já chegou ao destino, não repete. Marca recusada avisa uma vez. "Aplicar agora" cria a entrada da conta antes da primeira leva, para lembrar o que tratou, e conclui os adiamentos do que moveu. Desligar todas as regras ou restaurar um backup recomeça do e-mail mais novo. O arquivo guarda também marcas das últimas 500 mensagens tratadas, para a que a pessoa devolver à Caixa de Entrada ficar lá.
- **Limitação aceita (R6):** em servidor sem `MOVE`, uma queda entre a cópia e a retirada pode deixar a mensagem nas duas pastas.
- **Segurança e privacidade:** nunca exclui, nem move para a Lixeira. O aviso do e-mail novo pode aparecer antes de a regra agir.

## Tarefas

1. [x] Núcleo com testes no `fake_imap` (R1–R6).
2. [x] Rodada, comandos e tela (R1–R7).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `rules_need_a_condition_and_an_action`, `whole_addresses_match_exactly_and_pieces_match_inside`; mock | não verificado | não verificado |
| R2 | `rules_treat_only_new_mail_once_and_in_order` (IMAP falso); caso `mail_rules_case` do Autoteste | não verificado | não verificado |
| R3 | `applying_now_reaches_old_mail_and_respects_the_first_rule`; `mail_rules_case`; mock | não verificado | não verificado |
| R4 | `progress_survives_a_restart_and_a_failed_write_does_not_advance` (só no Autoteste) | não verificado | não verificado |
| R5, R6 | `rules_leave_mail_in_place_when_the_folder_is_missing`, `a_refused_move_leaves_the_mail_unread_and_asks_for_another_try`, `a_round_that_drops_still_tells_what_it_did`, `a_server_without_move_never_copies_twice`; no Autoteste, `applying_first_creates_the_entry_and_never_moves_an_old_one` (IMAP falso, com queda no meio) | não verificado | não verificado |
| R7 | só leitura do código | não verificado | não verificado |
