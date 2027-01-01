# 73 — Gerenciar pastas do e-mail

- **Estado:** implementada, conferência com contas reais e no app nativo pendente (pedido do usuário, 2026-12-31)
- **Versão:** 0.34.0
- **Relacionadas:** 25, 40, 42, 62, 68, 71

## Problema

Criar, renomear ou excluir uma pasta e esvaziar a Lixeira ou o Spam exige abrir o site do provedor.

## Fora do escopo

- Mover uma pasta para dentro de outra (renomear muda só o último nome).
- Mudar Caixa de Entrada, Enviados e as outras pastas especiais.
- Excluir pasta que tem subpastas: a pessoa exclui as de dentro antes.
- Fazer isso sem rede.

## Requisitos

- **R1.** O Papeo deve criar uma pasta na raiz ou dentro de outra, com nome de até 100 caracteres, acentos inclusive.
- **R2.** Se o nome for vazio, repetido, tiver o separador do servidor, `*`, `%` ou caractere de controle, então o Papeo deve recusar antes de falar com o servidor.
- **R3.** O Papeo deve renomear uma pasta comum. As regras, a pasta favorita e os itens da central que apontam para ela, ou para uma de dentro, devem acompanhar o nome novo.
- **R4.** Quando a pessoa excluir uma pasta com mensagens, o Papeo deve levar as mensagens à Lixeira e só então excluir a pasta vazia. No Gmail, a pasta é um marcador: sai só o marcador, e as mensagens continuam em Todos os e-mails.
- **R5.** Se a pasta tem subpastas, é especial ou é destino de uma regra, então o Papeo deve recusar a exclusão e dizer por quê.
- **R6.** O Papeo deve esvaziar só a Lixeira e o Spam, para sempre, depois de uma confirmação que diz quantas mensagens saem. O que chegar depois do clique fica.
- **R7.** As cópias locais das mensagens excluídas para sempre e das pastas excluídas ou renomeadas devem sair do computador.
- **R8.** Se a conexão cair no meio, então o Papeo deve dizer, reler as pastas e nunca excluir uma pasta com mensagens.

## Design

- **Módulos:** `papeo_core::mailbox::manage` (IMAP), `src-tauri/src/mail_folders.rs`, `MailFolderMenu.svelte`, `MailFolderBar.svelte`.
- **Dados persistidos:** nenhum campo novo.
- **Comandos e permissões:** `mail_folder_create`, `mail_folder_rename`, `mail_folder_delete`, `mail_folder_empty` na capability `default`.
- **Concorrência:** conexão de leitura da conta, fora da thread principal. O separador vem de `LIST "" ""`. A exclusão conta as mensagens de novo (`SELECT`) antes do `DELETE`. As regras mudam com a conexão ainda presa, para uma rodada delas não usar o nome antigo. Se a resposta do `RENAME` se perder, a lista do servidor diz se ele aconteceu.
- **Servidor sem `UIDPLUS`:** o `EXPUNGE` leva tudo o que está marcado na pasta. Com mensagem marcada por outro programa fora do que foi contado, o Papeo recusa antes de marcar.
- **Segurança e privacidade:** a conta é conferida antes e depois (`Scope`). O papel da pasta é o do servidor, não o que a tela diz.

## Limite conhecido

- Uma mensagem que chegue entre a última contagem e o `DELETE` sai com a pasta: o IMAP não tem exclusão condicional.
- Em servidor sem `MOVE` nem `UIDPLUS`, uma queda no meio da exclusão deixa cópias na Lixeira, e tentar de novo as repete. Nenhuma mensagem se perde.
- Se a resposta do `RENAME` se perder, as assinaturas (`SUBSCRIBE`) não acompanham: outros programas podem esconder a pasta. O Papeo a mostra.

## Tarefas

1. [x] Núcleo com servidor falso (R1, R2, R4–R6, R8).
2. [x] Comandos, regras, central e cópias locais (R3, R5, R7).
3. [x] Menu na barra de pastas (R1–R6).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | testes do núcleo com o servidor IMAP falso; mock no Chromium; [Autoteste](https://github.com/ygormteus/papeo/actions/runs/53009699912) | Autoteste | Autoteste |
| R2 | testes do núcleo com o servidor IMAP falso | — | — |
| R3 | testes de `follow_folder`; mock no Chromium; [Autoteste](https://github.com/ygormteus/papeo/actions/runs/53009699912) | Autoteste | Autoteste |
| R4 | testes do núcleo com o servidor IMAP falso; [Autoteste](https://github.com/ygormteus/papeo/actions/runs/53009699912). Gmail real não verificado | Autoteste | Autoteste |
| R5 | testes do núcleo com o servidor IMAP falso; mock no Chromium; [Autoteste](https://github.com/ygormteus/papeo/actions/runs/53009699912) | Autoteste | Autoteste |
| R6 | testes do núcleo com o servidor IMAP falso; mock no Chromium; [Autoteste](https://github.com/ygormteus/papeo/actions/runs/53009699912) | Autoteste | Autoteste |
| R7 | lido no código; não verificado | — | — |
| R8 | testes do núcleo com o servidor IMAP falso | — | — |
