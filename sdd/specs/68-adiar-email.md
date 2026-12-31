# 68 — Adiar um e-mail

- **Estado:** implementada (pedido do usuário, 2026-12-30)
- **Versão:** 0.33.0
- **Relacionadas:** 62 (central), 65 (lembrete)

## Problema

Um e-mail que só pode ser tratado amanhã fica na lista atrapalhando, ou é
arquivado e esquecido.

## Fora do escopo

- Mover a mensagem no servidor: em outros programas ela continua na Caixa de Entrada.
- Adiar conversas inteiras ou várias de uma vez.
- Avisar com o Papeo fechado.

## Requisitos

- **R1.** Na Caixa de Entrada, a pessoa deve poder adiar a mensagem para mais tarde hoje, amanhã cedo, segunda ou data e hora escolhidas.
- **R2.** Enquanto adiada, a mensagem não aparece na lista da pasta. A busca e os filtros continuam achando.
- **R3.** Na hora marcada, a mensagem deve voltar no topo da lista e contar nos prazos da central. Abrir ou dispensar conclui.
- **R4.** A pessoa deve poder ver as adiadas e cancelar o adiamento.
- **R5.** Se a pasta mudou no servidor (outra UIDVALIDITY), então o Papeo não deve esconder nenhuma mensagem por engano.
- **R6.** Se o adiamento não puder ser gravado, então a mensagem continua na lista e o erro aparece.

## Design

- **Módulos:** `communication/snooze.ts` (puro), `mail/MailSnooze.svelte` (escolha da hora), `mail/MailSnoozed.svelte` (seções "De volta" e "Adiados" no topo da lista), `MailReader`, `MailList`.
- **Dados persistidos:** um `Follow` comum da central, estado `snoozed`, chave `snooze-…`; versões antigas o leem como pendência.
- **Comandos e permissões:** nenhum novo (usa os da central).
- **Segurança e privacidade:** fica no quadro cifrado da conta. Nada vai para a rede.

- **Limites:** arquivar, mover ou excluir a mensagem conclui o adiamento; desfazer a traz de volta à lista, sem ele. "Marcar todas como lidas" inclui as adiadas.

## Tarefas

1. [x] Regras puras com teste (R1–R3, R5).
2. [x] Tela (R1–R6).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `tests/mail-snooze.test.mjs`; mock, também só pelo teclado | não verificado | não verificado |
| R2 | mock (some da lista); busca e filtros: só leitura do código | não verificado | não verificado |
| R3 | mock com o relógio adiantado (seção "De volta" e número da central; dispensar conclui) | não verificado | não verificado |
| R4 | mock (seção "Adiados", cancelar e desfazer) | não verificado | não verificado |
| R5 | `tests/mail-snooze.test.mjs` | não verificado | não verificado |
| R6 | só leitura do código | não verificado | não verificado |
