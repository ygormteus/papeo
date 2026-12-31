# 70 — Alerta de remetente suspeito

- **Estado:** implementada (pedido do usuário, 2026-12-30)
- **Versão:** 0.33.0
- **Relacionadas:** 25 (contatos), 09

## Problema

Golpe comum: o nome é de alguém conhecido, o endereço não. O leitor mostra o
nome em destaque e a diferença passa.

## Fora do escopo

- Consultar listas ou serviços externos.
- Dizer que uma mensagem é segura.
- Bloquear, mover ou apagar.

## Requisitos

- **R1.** Se o nome do remetente é igual ao de alguém para quem a pessoa já escreveu e o endereço é outro, desconhecido, então a mensagem deve mostrar um aviso com os dois endereços.
- **R2.** Se o nome do remetente traz um endereço de e-mail diferente do verdadeiro, então a mensagem deve avisar.
- **R3.** Se a resposta vai para um domínio diferente do de quem escreveu, então o editor deve avisar, menos em listas de e-mail.
- **R4.** A pessoa deve poder dizer que conhece o endereço, e o aviso não volta para ele.
- **R5.** Nome de uma palavra só não gera o aviso de R1 (há muitas "Ana").

## Design

- **Módulos:** `address_book` (`suspicion`), `mail/suspicious.ts` (puro), `MailMessage.svelte`, `mail/compose.ts`.
- **Comandos e permissões:** `mail_sender_check` e `mail_sender_known` na capability `default`.
- **Segurança e privacidade:** tudo local, com os contatos que o Papeo já guarda. "Já escreveu para" só conta na pasta Enviados: em outra, um remetente forjado tornaria o golpista conhecido.
- **Limites:** nome com " via " (listas) e endereços de robô não geram o aviso; letras parecidas de outro alfabeto passam. Contatos gravados por versões anteriores valem como estão.

## Tarefas

1. [x] Núcleo e regras puras com testes (R1–R3, R5).
2. [x] Tela (R1–R4).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R5 | `warns_when_a_known_name_comes_from_another_address` | não verificado | não verificado |
| R2 | `warns_when_the_name_shows_another_address_until_trusted`; mock | não verificado | não verificado |
| R3 | `tests/mail-reply.test.mjs` | não verificado | não verificado |
| R4 | `warns_when_the_name_shows_another_address_until_trusted`; mock | não verificado | não verificado |
