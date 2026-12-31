# 67 — Escolher de qual endereço enviar

- **Estado:** implementada (pedido do usuário, 2026-12-30)
- **Versão:** 0.33.0
- **Relacionadas:** 09 (R20, meus endereços), 16, 18, 41

## Problema

Quem tem outros endereços na mesma caixa recebe por eles, mas só responde
pelo principal. Quem escreveu para o endereço da empresa recebe a resposta de
outro.

## Fora do escopo

- Conferir no provedor se o endereço pode enviar.
- Assinatura por endereço.
- Mais de uma conta no mesmo editor.

## Requisitos

- **R1.** Se a conta tem outros endereços, então o editor deve deixar escolher o remetente entre o principal e eles.
- **R2.** Ao responder, o Papeo deve escolher o endereço que recebeu a mensagem; na dúvida, o principal.
- **R3.** A escolha deve continuar no rascunho, no desfazer, no agendado e na janela separada.
- **R4.** Se o endereço escolhido não está mais em Meus endereços na hora de sair, então o Papeo não deve enviar e deve dizer por quê.
- **R5.** Mensagem enviada por outro endereço conta como da própria pessoa (contatos, lembrete, conversas).

## Design

- **Módulos:** `Draft.from`, `build_as` e `open_draft` em `mailbox.rs`; `DraftView.from`; `replyFrom` em `mail/recipients.ts`; `MailComposer`. Rascunho com endereço que saiu da lista salva pelo principal e guarda o escolhido em `X-Papeo-From` (só no rascunho): o editor volta com ele, e o envio recusa.
- **Dados persistidos:** `Draft.from` com `serde(default)`: fila antiga envia pelo principal.
- **Segurança e privacidade:** só entra endereço cadastrado em Meus endereços; o endereço livre é recusado no backend. O provedor pode recusar ou trocar o remetente (o Gmail troca se o endereço não estiver configurado lá).

## Tarefas

1. [x] Backend com testes (R1, R3–R5).
2. [x] Editor e resposta (R1–R3).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | mock (o campo "De" só aparece com outros endereços) | não verificado | não verificado |
| R2 | `tests/mail-reply.test.mjs` | não verificado | não verificado |
| R3 | só leitura do código e tipos; servidor real: não verificado | não verificado | não verificado |
| R4 | `a_removed_sender_stays_in_the_draft_and_blocks_the_send` (só no Autoteste); caso `mail_alias_case` do Autoteste | não verificado | não verificado |
| R5 | só leitura do código | não verificado | não verificado |
