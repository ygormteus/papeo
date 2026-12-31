# 74 — Convite na agenda e lembrete

- **Estado:** implementada, conferência com contas reais e no app nativo pendente (pedido do usuário, 2026-12-31)
- **Versão:** 0.34.0
- **Relacionadas:** 07, 62, 69

## Problema

Aceitar um convite no Papeo não põe a reunião em lugar nenhum: a pessoa precisa abrir o anexo ou anotar.

## Fora do escopo

- Gravar em Google Agenda, Outlook ou CalDAV pela rede.
- Atualizar ou tirar da agenda um evento que mudou.
- Lembrete para cada dia de um evento que se repete.

## Requisitos

- **R1.** Quando a pessoa clicar em **Adicionar à agenda**, o Papeo deve abrir o evento no programa de calendário do computador, que pede a confirmação dele.
- **R2.** O arquivo aberto deve ter só título, local, datas, fuso, repetição e identificador. Alarmes, anexos, links, convidados e textos do convite ficam de fora.
- **R3.** Se nenhum programa abrir o arquivo, então o Papeo deve dizer e deixar o arquivo na pasta de downloads.
- **R4.** Quando a pessoa clicar em **Criar lembrete**, o Papeo deve criar uma tarefa com o título, avisando 15 minutos antes. Evento de dia inteiro vira tarefa para o dia.
- **R5.** Convite cancelado, passado ou com data não reconhecida não oferece lembrete; o cancelado também não oferece a agenda.

## Design

- **Módulos:** `papeo_core::invitation::event`, `src-tauri/src/mailbox.rs`, `MailMessage.svelte`, `mail/invitation.ts`.
- **Comandos e permissões:** `mail_invitation_calendar` na capability `default`; a tarefa usa o comando que já existe.
- **Segurança e privacidade:** o convite é texto de fora; só passam as linhas de R2, relidas da mensagem no servidor (ou da cópia guardada).

## Tarefas

1. [x] Núcleo com testes (R2).
2. [x] Comando e botões (R1, R3–R5).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | não verificado (abre um programa do computador) | — | — |
| R2 | testes de `invitation::event` | — | — |
| R3 | mock no Chromium (`?semagenda`) | — | — |
| R4 | mock no Chromium | — | — |
| R5 | não verificado | — | — |
