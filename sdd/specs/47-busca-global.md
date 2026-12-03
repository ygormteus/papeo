# 47 — Busca global

- **Estado:** aprovada
- **Versão:** —
- **Relacionadas:** 07 (tarefas e anotações), 09 (leitor), 25 (contatos),
  27 (lista guardada), 29 (Talk), 34 (Início), 36 (documentos recentes)

## Problema

A paleta (`src/lib/CommandPalette.svelte`) acha contas, conversas recentes,
tarefas, anotações e configurações, mas não acha um e-mail, uma sala do
Talk ou um documento recente. Quem lembra "aquele e-mail da proposta"
precisa abrir o leitor, escolher a pasta e digitar a busca lá.

## Fora do escopo

- Buscar dentro das páginas dos sites remotos (WhatsApp, Slack etc.):
  o Papeo não lê o conteúdo deles. O que já existe ("Buscar contato ou
  grupo", que manda a busca ao site) continua como está.
- Buscar dentro do texto de documentos, PDFs e planilhas.
- Buscar nas mensagens antigas do Talk (só salas e a última mensagem; ver
  Perguntas).
- Índice permanente em disco do conteúdo dos e-mails.
- Buscar em todas as pastas de e-mail (só Caixa de Entrada e Enviados).

## Requisitos

### Abrir e usar

- **R1.** O atalho Ctrl/Cmd+Shift+F deve abrir a busca global (a mesma
  janela da paleta, com a busca já em modo "tudo"); a paleta atual (⌘K)
  continua como está e passa a incluir os mesmos grupos novos.
- **R2.** Com o app bloqueado, o atalho e a busca não devem abrir, e uma
  busca aberta deve fechar ao bloquear (como já ocorre com a paleta).
- **R3.** O Papeo deve mostrar resultados agrupados por fonte, nesta
  ordem: E-mail, Talk, Documentos, Tarefas, Anotações. Cada grupo mostra
  até 5 itens, com "ver mais" que abre o grupo inteiro.
- **R4.** As setas devem percorrer os resultados entre grupos, Enter abre o
  item e Esc fecha; cada item tem papel e nome acessíveis.

### Fontes locais (sem rede)

- **R5.** Tarefas, anotações (de contatos) e documentos recentes devem ser
  buscados na memória, sem acento e sem diferenciar caixa, a cada tecla.
- **R6.** Documentos recentes devem vir de `docs_recent`; abrir um deles
  deve abrir o PDF ou a planilha no lugar certo e, se o arquivo sumiu,
  mostrar o aviso já usado hoje pelos recentes.
- **R7.** O Papeo não deve buscar nada nas webviews `svc-*` nem injetar
  script nelas por causa desta busca.

### E-mail

- **R8.** Para cada conta com leitor, o Papeo deve primeiro mostrar, sem
  rede, as mensagens da lista guardada (`mail_cached`, spec 27) cujo
  remetente, destinatário, assunto ou prévia contenham o texto.
- **R9.** Depois de 400 ms sem digitar e com pelo menos 3 caracteres, o
  Papeo deve pedir ao servidor a busca IMAP da Caixa de Entrada e de
  Enviados de cada conta (mesma busca do leitor, `UID SEARCH`), até 5
  resultados por conta e pasta, e juntar o resultado ao local sem
  duplicar.
- **R10.** Uma nova digitação deve ignorar a resposta atrasada da busca
  anterior; o texto é cortado em 200 caracteres.
- **R11.** O Papeo não deve buscar em conta cujo leitor esteja sem conexão,
  com senha recusada ou ainda conectando: o grupo mostra "<conta>: sem
  conexão" ou "senha recusada" em vez de resultados, sem tentar reconectar
  por causa da busca.
- **R12.** No máximo 2 buscas IMAP devem correr ao mesmo tempo; as demais
  esperam. Sair da busca cancela o que não começou.
- **R13.** Abrir um resultado de e-mail deve abrir o leitor da conta com a
  mensagem aberta, levando a geração (UIDVALIDITY) do resultado (spec 09
  R15); se a geração mudou, abre a busca com o assunto.

### Talk

- **R14.** Para cada conta de Talk conectada, o Papeo deve buscar nas salas
  (nome e última mensagem) já carregadas ou pedir a lista uma vez
  (`talk_rooms`) quando a busca abrir, sem acordar o site.
- **R15.** Abrir uma sala deve abrir o leitor do Talk na conversa (pelo
  mesmo caminho do aviso: `papeo://talk-reveal`).
- **R16.** Conta de Talk só pelo site (sem leitor) ou com login pendente
  não deve entrar na busca; o grupo diz que o leitor está desligado.

### Privacidade e custo

- **R17.** A busca não deve gravar o texto digitado nem os resultados em
  disco, nem em histórico; o resultado de e-mail vindo do servidor fica só
  na memória e some ao fechar a busca.
- **R18.** O texto digitado só deve ir ao servidor de e-mail da própria
  conta e ao servidor Nextcloud da própria conta; nunca a terceiros.
- **R19.** A busca em rede deve ser desligável em Configurações → Geral
  ("Buscar e-mails no servidor pela busca global", padrão ligado); desligada,
  só valem a lista guardada e as fontes locais.
- **R20.** Se uma fonte falhar, então o Papeo deve mostrar o erro só no
  grupo dela e manter as demais.

## Perguntas

Respondidas pelo Ygor em 2026-12-02: valem as recomendações, salvo
decisão anotada no item.

- [x] Atalho: Ctrl/Cmd+Shift+F separado ou só estender o ⌘K? Recomendado:
  os dois, abrindo a mesma janela (o novo já em modo "tudo").
- [x] Pastas de e-mail buscadas: só Caixa de Entrada e Enviados?
  Recomendado: sim; cada pasta é um `SELECT` e custo de rede por conta.
- [x] Buscar o texto das mensagens do Talk? Recomendado: não na primeira
  versão (precisa confirmar se a API do servidor oferece busca de
  mensagens; a confirmar), só salas e última mensagem.
- [x] Buscar no servidor de e-mail a cada tecla após o atraso, ou só com
  Enter? Recomendado: atraso de 400 ms, mínimo de 3 letras, e Enter força.
- [x] Mínimo de caracteres e limite por grupo (3 e 5). Recomendado: manter.
- [x] Mostrar anotações com a linha que bateu, como a paleta faz hoje?
  Recomendado: sim.
- [x] Anotações aqui são as dos contatos (`org.contacts[].note`, spec 07),
  não `src/lib/notes.ts` (notas de versão). Confirmar com o dono do
  produto. Recomendado: contatos.

## Design

- **Módulos:** `src/lib/CommandPalette.svelte` ganha o modo "tudo", os
  grupos novos e o estado por fonte; hoje o `entries` já monta Contas,
  Conversas recentes, Tarefas e Anotações (`org.tasks`, `org.contacts`) e
  usa `tasks.ts` (`contactLabel`, `contactOf`, `whenLabel`). O atalho entra
  no tratamento de comandos de `src/App.svelte` (`handleCommand`,
  `paletteOpen`); o atalho nativo do menu/aceleradores é a confirmar em
  `src-tauri/src/menu.rs`. Novo `src/lib/globalSearch.ts` (puro: normaliza,
  junta, deduplica, ordena; testável com `.test.mjs`).
- **E-mail:** a busca por servidor é a de `papeo_core::mailbox`
  (`Reader::list_from` / `search`, `QUERY_MAX` 200, `PAGE_SIZE` 50) via
  `mail_list` com `query`; em `src-tauri/src/mailbox.rs` a função `list`
  só pasta a pasta. Proposta: um comando novo `mail_search_global(id, query)`
  que reaproveita `with_reader` e devolve até 5 resumos por pasta com
  `validity`, sem chamar `mail_cache::put_list` (nada gravado) e sem
  `address_book::note` (a busca não ensina endereços). Lista guardada:
  `mail_cached` (`papeo_core::mail_cache`).
- **Abrir resultado:** e-mail por `papeo://mail-reveal` (`{id, query, uid,
  validity}`, emitido em `src-tauri/src/webviews.rs`, `open_chat`;
  consumido em `App.svelte`/`DetachedReader.svelte` e `MailReader`
  `reveal`); Talk por `papeo://talk-reveal` (`onTalkReveal`); documento
  pelo caminho já usado por `RecentDocs.svelte`/`sheetApi`.
  Mudança de contrato: o `mail-reveal` hoje nasce do aviso de e-mail novo;
  o comando novo `mail_reveal(id, folder, uid, validity)` leva também a
  pasta (a confirmar se `reveal` aceita pasta; hoje só `uid` e
  `validity`).
- **Dados persistidos:** só `Settings.mail_global_search` (`bool`, padrão
  `true`; arquivo antigo lê `true`; entra no backup e na sincronização como
  as outras preferências; `set_preferences` aceita). Nada mais em disco
  (R17).
- **Comandos e permissões:** `mail_search_global` e `mail_reveal` em
  `COMMANDS` (`src-tauri/build.rs`) e capability `default` (só `ui`); com
  `ensure_unlocked`; `api.ts` e `devMock.ts`. `talk_rooms` e `docs_recent`
  já existem. Atualizar `sdd/arquitetura.md` (§7.1).
- **Concorrência:** a busca IMAP usa a conexão do leitor da conta
  (`with_reader`) em `spawn_blocking` (`blocking` em `mailbox.rs`), sem
  `AppState::lock()` durante a espera; semáforo de 2 buscas (R12). Nenhum
  `add_child`, webview ou bandeja é tocado. Uma busca longa não deve
  bloquear o leitor aberto: a busca espera a conexão em vez de forçá-la (a
  confirmar o comportamento de `with_reader` sob uso).
- **Segurança e privacidade:** sites `svc-*` não recebem o comando nem o
  texto (R7, R18). O texto digitado vai só ao servidor da conta. A busca
  global não muda sinalizadores (`BODY.PEEK` já é usado pelas listas);
  resultado não marca como lida a mensagem até ser aberta.
- **i18n:** frases novas em `src/lib/i18n/en/shell.ts` e `mail.ts`; avisos do
  backend em `crates/papeo-core/src/i18n/en_app.rs`.
- **Plataformas:** atalho Cmd no macOS, Ctrl no Windows; sem outra
  diferença.

## Tarefas

1. [ ] `globalSearch.ts` puro: normalizar, agrupar, deduplicar, limites
   (R3, R5, R10) — teste: `globalSearch.test.mjs`.
2. [ ] Preferência `mail_global_search` (R19) — teste:
   `mail_global_search_defaults_to_true` (arquivo antigo).
3. [ ] `mail_search_global` com limite de concorrência e sem gravar nada
   (R9, R11, R12, R17) — teste: servidor IMAP falso do núcleo (2 pastas,
   limite 5; conta sem conexão não tenta reconectar).
4. [ ] `mail_reveal` e abertura por geração (R13) — teste: geração
   diferente cai na busca por assunto.
5. [ ] Interface: atalho, modo "tudo", grupos, erro por grupo, teclado
   (R1–R4, R8, R14–R16, R20) — teste: `pnpm dev` (`?demo`), claro/escuro,
   390×844 e 1280×800, teclado.
6. [ ] Documentos e Talk (R6, R14, R15) — teste: mock e `globalSearch.test.mjs`.
7. [ ] Catálogo en e arquitetura (§7.1) — teste: teste de chaves existente.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | — | — | — |
| R2 | — | — | — |
| R3 | — | — | — |
| R4 | — | — | — |
| R5 | — | — | — |
| R6 | — | — | — |
| R7 | — | — | — |
| R8 | — | — | — |
| R9 | — | — | — |
| R10 | — | — | — |
| R11 | — | — | — |
| R12 | — | — | — |
| R13 | — | — | — |
| R14 | — | — | — |
| R15 | — | — | — |
| R16 | — | — | — |
| R17 | — | — | — |
| R18 | — | — | — |
| R19 | — | — | — |
| R20 | — | — | — |
