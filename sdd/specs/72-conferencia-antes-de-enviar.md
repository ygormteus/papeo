# 72 — Conferência antes de enviar

- **Estado:** implementada, conferência no app nativo pendente (pedido do usuário, 2026-12-31)
- **Versão:** 0.34.0
- **Relacionadas:** 31, 41, 62 (aviso de anexo), 67

## Problema

Depois da espera para desfazer, um e-mail sem assunto, com a lista inteira de endereços à vista ou com alguém de fora da empresa não volta. O editor só avisa do anexo esquecido.

## Fora do escopo

- Impedir o envio: a pessoa sempre pode enviar assim mesmo.
- Conferir o conteúdo do texto além da menção a anexo.
- Cadastrar domínios da empresa: vale o domínio do remetente.

## Requisitos

- **R1.** Quando a pessoa enviar ou agendar com o assunto vazio, o Papeo deve perguntar antes.
- **R2.** Se Para e Cc somam 10 endereços ou mais, então o Papeo deve avisar que todos se veem e lembrar do Cco.
- **R3.** Se o domínio do remetente não é de um provedor público e o e-mail mistura colegas e pessoas de fora, então o Papeo deve listar os endereços de fora.
- **R4.** Numa resposta, quem já estava na conversa ao abrir o editor não conta como novidade em R2 e R3.
- **R5.** O Papeo deve juntar os avisos, inclusive o do anexo, numa pergunta só. A confirmação vale só para o conteúdo e a ação mostrados: mudar algo pergunta de novo.

## Design

- **Módulos:** `src/lib/mail/check.ts` (puro), `MailComposer.svelte`.
- **Dados persistidos, comandos e permissões:** nenhum.
- **Segurança e privacidade:** tudo no computador; nada é consultado na rede.

## Limite conhecido

- Ao levar uma resposta em edição para outra janela, os destinatários daquele momento passam a contar como quem já estava na conversa (R4).

## Tarefas

1. [x] Regras com testes (R1–R4).
2. [x] Diálogo no editor (R5).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `tests/mail-check.test.mjs`; mock no Chromium | — | — |
| R2 | `tests/mail-check.test.mjs`; mock no Chromium | — | — |
| R3 | `tests/mail-check.test.mjs`; mock no Chromium | — | — |
| R4 | `tests/mail-check.test.mjs`; mock no Chromium | — | — |
| R5 | mock no Chromium (os quatro avisos juntos, claro e escuro) | — | — |
