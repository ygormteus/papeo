# 76 — Backup automático

- **Estado:** implementada, conferência no app nativo pendente (pedido do usuário, 2026-12-31)
- **Versão:** 0.34.0
- **Relacionadas:** 08, 11

## Problema

O backup depende de a pessoa lembrar de exportar. Um disco com defeito leva contas, configurações, tarefas e anotações.

## Fora do escopo

- Guardar logins, senhas, conversas ou e-mails (o mesmo que o backup manual).
- Cifrar o arquivo: o aviso do backup manual vale aqui.
- Enviar para uma nuvem: a pessoa pode escolher uma pasta sincronizada.

## Requisitos

- **R1.** Desligado por padrão. Quando a pessoa escolher uma pasta, o Papeo deve gravar uma cópia na hora e depois uma por semana, com o app aberto.
- **R2.** O Papeo deve manter as 8 cópias mais novas deste computador e nunca tocar em outro arquivo da pasta, nem nas cópias de outro computador.
- **R3.** Se a pasta sumir ou recusar a gravação, então o Papeo deve mostrar o motivo em Configurações, tentar de novo a cada hora e não criar a pasta.
- **R4.** Enquanto o Papeo estiver bloqueado, ou as contas ou tarefas não puderem ser lidas do disco, o Papeo não deve gravar cópia: uma cópia incompleta empurraria as boas para fora.
- **R5.** O Papeo deve mostrar quando foi a última cópia e oferecer **Fazer agora**, **Trocar pasta** e **Desligar**. Desligar mantém os arquivos.
- **R6.** A pasta e a data são deste computador: não vão no arquivo de backup, e restaurar não as muda.
- **R7.** Cada cópia deve abrir em **Importar…** como um backup comum.
- **R8.** Quando a pessoa usar **Esqueci o PIN**, o Papeo deve desligar o backup automático e manter os arquivos: as tarefas são apagadas, e cópias sem elas empurrariam as boas para fora.

## Design

- **Módulos:** `papeo_core::auto_backup` (nome, prazo, rodízio), `src-tauri/src/auto_backup.rs`, `BackupSection.svelte`.
- **Dados persistidos:** `auto-backup.json` na pasta do app (pasta, identificador deste computador, última cópia, último erro). Fora de `services.json`, então fora do backup e da sincronização.
- **Comandos e permissões:** `auto_backup_state`, `auto_backup_set`, `auto_backup_now` na capability `default`.
- **Gravação:** a cópia nasce como `.parcial`, é conferida e só então troca a do dia e entra no rodízio.
- **Concorrência:** roda no laço de manutenção, em thread própria, sem segurar `AppState::lock()` no disco.

## Tarefas

1. [x] Núcleo com testes (R2, R3, R7).
2. [x] Rodada, comandos e tela (R1, R3–R6).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | testes do núcleo (prazo); mock no Chromium; [Autoteste](https://github.com/ygormteus/papeo/actions/runs/53009699912) | Autoteste | Autoteste |
| R2 | testes do núcleo | — | — |
| R3 | mock no Chromium (`?backupfalha`); [Autoteste](https://github.com/ygormteus/papeo/actions/runs/53009699912) | Autoteste | Autoteste |
| R4 | lido no código; não verificado | — | — |
| R5 | mock no Chromium; [Autoteste](https://github.com/ygormteus/papeo/actions/runs/53009699912) | Autoteste | Autoteste |
| R6 | lido no código; não verificado | — | — |
| R7 | testes do núcleo; [Autoteste](https://github.com/ygormteus/papeo/actions/runs/53009699912) | Autoteste | Autoteste |
| R8 | lido no código; não verificado | — | — |
