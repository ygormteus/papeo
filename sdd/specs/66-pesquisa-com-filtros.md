# 66 — Pesquisa de e-mail com filtros

- **Estado:** implementada (pedido do usuário, 2026-12-30)
- **Versão:** 0.33.0
- **Relacionadas:** 09 (e-mail), 28 (filtros rápidos), 47 (busca global)

## Problema

A busca do leitor procura um texto solto na pasta aberta. Para achar "o boleto
que a Ana mandou em maio" é preciso rolar a lista e trocar de pasta.

## Fora do escopo

- Índice dos e-mails em disco.
- Misturar mensagens de várias pastas numa lista só (as ações valem por pasta).
- Mudar a busca global.

## Requisitos

- **R1.** A busca do leitor deve ter filtros opcionais: de, para (inclui Cc), assunto, desde e até (dias inteiros, pela data em que o servidor recebeu). Eles se somam ao texto e aos filtros rápidos.
- **R2.** A paginação e a volta à lista devem manter os filtros; limpar a busca limpa todos.
- **R3.** Quando a pessoa pedir **Procurar em outras pastas**, o Papeo deve dizer quantas mensagens batem em cada pasta, e escolher uma abre a busca nela.
- **R4.** Se a procura nas pastas passar do tempo ou uma pasta falhar, então o Papeo deve mostrar o que achou e avisar que faltou parte.
- **R5.** A busca nunca muda nada no servidor.

## Design

- **Módulos:** `papeo_core::mail_search::SearchTerms`; `Reader::list_terms` e `count_terms`; `mail/MailSearch.svelte`; `MailReader`.
- **Comandos e permissões:** `mail_list` ganha `terms` opcional; `mail_search_folder` novo na capability `default`: a tela pergunta uma pasta por vez, com teto de 60 s, e para ao mudar a pergunta. Uma ação da pessoa entra entre duas pastas. Abrir a busca em outra pasta esvazia a lista antes: os UIDs são da pasta anterior.
- **Segurança e privacidade:** os valores vão como texto entre aspas ou literal IMAP; controles são tirados. Nada novo fica em disco.

## Tarefas

1. [x] Núcleo com testes no `fake_imap` (R1, R3–R5).
2. [x] Comandos, mock e tela (R1–R4).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `search_terms_add_up_and_reach_the_server_as_text`, `dates_cover_whole_days_and_reject_what_does_not_exist` (IMAP falso); mock | não verificado | não verificado |
| R2 | mock (Limpar e abrir em outra pasta); paginação: só leitura do código | não verificado | não verificado |
| R3 | mock ("Projetos (3)" abre as 3); caso `mail_alias_case` do Autoteste | não verificado | não verificado |
| R4 | mock com `?buscafalha`; o teto de 60 s: só leitura do código | não verificado | não verificado |
| R5 | só leitura do código (`SELECT` e `UID SEARCH`, sem marcar nada) | não verificado | não verificado |
