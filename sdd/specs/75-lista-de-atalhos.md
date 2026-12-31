# 75 — Lista de atalhos

- **Estado:** implementada, conferência no app nativo pendente (pedido do usuário, 2026-12-31)
- **Versão:** 0.34.0
- **Relacionadas:** 28, 47

## Problema

O leitor de e-mail e o app têm atalhos de teclado que ninguém descobre: não há uma tela com eles.

## Fora do escopo

- Trocar as teclas.

## Requisitos

- **R1.** Quando a pessoa apertar `?` no leitor de e-mail, fora de um campo de texto, ou escolher **Atalhos do teclado** na busca (⌘K / Ctrl K), o Papeo deve mostrar a lista.
- **R2.** A lista deve separar os atalhos do app e os do e-mail, com as teclas do sistema em uso (⌘ no Mac, Ctrl no Windows).
- **R3.** A lista deve mostrar só atalhos que existem.

## Design

- **Módulos:** `src/lib/shortcuts.ts` (dados), `ShortcutsDialog.svelte`, `MailReader.svelte`, `App.svelte`.

## Tarefas

1. [x] Lista, diálogo e entradas (R1–R3).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | mock no Chromium, pela tecla e pela busca | — | — |
| R2 | mock no Chromium, com as teclas do Windows (Ctrl); as do Mac, não verificado | — | — |
| R3 | conferida com os tratadores do código | — | — |
