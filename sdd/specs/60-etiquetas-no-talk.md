# 60 — Etiquetas em mensagens no leitor do Talk

- **Estado:** implementada (pedido do usuário, 2026-12-10; conferência no app nativo pendente)
- **Versão:** 0.29.0
- **Relacionadas:** 57 (etiquetas em mensagens no leitor do WhatsApp), 29
  (Talk pelo leitor), 32 (leitor em janela separada), 51 (arquivos do
  Nextcloud), 59 (transcrição no Talk)

## Problema

A spec 57 deu etiquetas às mensagens do leitor do WhatsApp e deixou o Talk
de fora: o Talk não guarda mensagens no computador, então a etiqueta
precisa de um armazenamento próprio. Na resposta à pergunta da spec 57, o
Ygor pediu as etiquetas também no Talk, numa etapa própria (2026-12-10).

## Fora do escopo

- Guardar cópia dos arquivos da mensagem etiquetada (áudio, foto,
  documento): eles ficam no Nextcloud; a etiqueta guarda só os nomes.
- Guardar a transcrição de um áudio na etiqueta (a spec 59 não guarda o
  texto).
- Etiquetas no backup e na sincronização entre computadores (como na 57).
- Etiquetas do Talk e do WhatsApp numa lista só.
- Chegar a uma mensagem etiquetada mais antiga do que as 1.000 últimas
  mensagens carregáveis de uma vez (a cópia aparece no lugar).
- Etiquetar várias mensagens de uma vez; cores de etiqueta; etiquetas no
  Talk aberto como site.

## Requisitos

- **R1.** Em cada mensagem de uma conversa do leitor do Talk, a pessoa deve
  poder etiquetá-la: um nome (até 40 caracteres, obrigatório) e uma
  anotação opcional (até 500). O Papeo guarda sozinho o dia e a hora em que
  a etiqueta foi posta. Os nomes já usados na conta aparecem como sugestão.
  A etiqueta fica neste computador: pôr, mudar e tirar não dependem de
  conexão com o Nextcloud.
- **R2.** A mensagem etiquetada deve mostrar, na conversa, o nome da
  etiqueta e a data em que foi posta; o clique abre a etiqueta para mudar o
  nome ou a anotação (a data continua a da criação) ou para tirá-la.
- **R3.** O leitor deve ter uma lista "Etiquetas" com todas as mensagens
  etiquetadas da conta, das postas por último para as primeiras, com nome,
  data da etiqueta, conversa, quem enviou, data da mensagem e um trecho; a
  lista filtra por nome de etiqueta, pelo que a pessoa digitar (nome,
  anotação, texto, conversa, nome de arquivo) e, com uma conversa aberta
  que tenha etiquetas, por "só desta conversa".
- **R4.** Quando a pessoa clicar numa etiqueta da lista, o Papeo deve abrir
  a conversa e ir até a mensagem, carregando as anteriores até ela (no
  máximo 20 blocos, 1.000 mensagens). Se a conversa não estiver mais na
  lista ou a mensagem não for encontrada (apagada, expirada, antiga demais
  ou sem conexão), deve mostrar a cópia guardada com a etiqueta, dizendo
  isso.
- **R5.** A etiqueta deve guardar a própria cópia da mensagem: o texto (até
  4.000 caracteres), quem enviou, a data, o nome da conversa e os nomes dos
  arquivos (até 10). A cópia continua à mão sem conexão.
- **R6.** Quando o Papeo receber do servidor (ao abrir a conversa, carregar
  as anteriores ou chegar mensagem nova com ela aberta) que uma mensagem
  etiquetada foi apagada, a cópia deve perder o texto e os nomes dos
  arquivos; a etiqueta fica, com a marca de apagada. Quando receber a
  mensagem com outro texto (editada), a cópia deve acompanhar. Sem a
  conversa carregada, o Papeo não fica sabendo e a cópia fica como estava.
- **R7.** Sair da conta do Talk, remover a conta e "Esqueci o PIN" devem
  apagar as etiquetas dela. Conectar de novo a mesma conta (senha de app
  recusada, por exemplo) as mantém. Se a conta conectada passar a ser
  outra (outro servidor ou outro usuário), as etiquetas da anterior não
  devem aparecer e são apagadas. Antes de desconectar o Talk com
  etiquetas, o leitor avisa que elas serão apagadas e pede a confirmação.
- **R8.** Limite: 500 etiquetas por conta. No limite, o Papeo recusa a nova
  e diz por quê; mudar uma que já existe continua valendo.
- **R9.** Com o app bloqueado, o Papeo não deve mostrar, pôr, mudar nem
  tirar etiquetas.
- **R10.** Se a mensagem for uma linha do sistema (entrou, saiu, chamada),
  então o Papeo não deve oferecer a etiqueta.
- **R11.** Se o arquivo das etiquetas tiver sido gravado por um Papeo mais
  novo, então o Papeo não deve mostrá-las nem gravar por cima: recusa a
  etiqueta nova dizendo para atualizar. Arquivo ilegível é posto de lado
  (`labels.json.bad`), e a conta segue com etiquetas novas; se nem pôr de
  lado der, o Papeo também não grava por cima e pede para abrir de novo.
  Uma entrada malformada não derruba as outras, e o arquivo como estava
  fica guardado ao lado.

## Perguntas

- [ ] Sair da conta do Talk apaga as etiquetas (R7)? Padrão adotado: sim,
  como desvincular o WhatsApp (a cópia tem o texto das mensagens da conta
  que saiu). A alternativa é mantê-las para quando a mesma conta voltar.
- [ ] Guardar também a cópia do arquivo de áudio etiquetado, como no
  WhatsApp? Padrão adotado: não; o arquivo fica no Nextcloud e a etiqueta
  guarda o nome dele.
- [ ] Mensagem muito antiga (além das 1.000 últimas): hoje a lista mostra a
  cópia em vez de abrir a conversa nela. Vale buscar a mensagem no
  servidor pelo número e abrir a conversa naquele ponto?

## Design

- **Módulos:**
  - `crates/papeo-core/src/talk_labels.rs` (novo, sem Tauri nem rede):
    `Owner` (servidor e id do usuário, o mesmo quando a pessoa entra com
    outro nome de login), `Label` (conversa, nome da conversa,
    nome, anotação, data e a cópia `Kept`), `Book` (as etiquetas de uma
    conta e se o arquivo está bloqueado), `load`/`save`, `set`, `remove`,
    `observe` (o que uma resposta do chat diz de cada mensagem: como está
    agora ou apagada, inclusive pela mensagem respondida e pelas linhas
    escondidas `message_deleted` e `message_edited`) e `sync`.
  - `src-tauri/src/talk_labels.rs` (novo): o livro de cada conta na
    memória (`TalkLabels`), `list`, `set`, `remove`, `seen` (chamado por
    `talk::messages` e `talk::wait` com a resposta do servidor) e as
    limpezas `forget` (sair da conta: memória e pasta), `account_changed`
    (o login trocou a conta por outra: a pasta da anterior sai na hora;
    conta gravada antes de haver o id do usuário que reconecta com o mesmo
    servidor e login é a mesma pessoa, e as etiquetas seguem com ela),
    `prune` (a cada mudança de contas, as que saíram deixam a memória) e
    `drop_all` ("Esqueci o PIN").
  - Interface: `src/lib/talkLabels.ts` (puro: a etiqueta do Talk no
    formato que a lista e o diálogo do WhatsApp já entendem, o que pode
    ser etiquetado, a cópia que vai para o backend); `TalkReader.svelte`
    ganha o botão "Etiquetar" nas ações da mensagem, a marca na mensagem
    (depois do texto: no alto, as ações da mensagem ficariam por cima
    dela) e o botão "Etiquetas" na barra das conversas. `LabelDialog.svelte`
    e `LabelsPanel.svelte` (spec 57) são reaproveitados, com os textos que
    falam de áudio e de "guardada na conversa" trocáveis por quem os usa.
    A tela carrega a lista ao conectar, recebe a lista nova a cada mudança
    e a pede de novo ao abrir "Etiquetas" (a cópia pode ter mudado, R6).
- **Dados persistidos:** `sessions/<sessão>/papeo-talk/labels.json`
  (`{v: 1, owner: {server, uid}, labels: [...]}`, gravação atômica). A
  pasta da sessão já some ao remover a conta e em "Esqueci o PIN". Arquivo
  de outra conta (`owner` diferente) é apagado ao ser lido, com o
  `labels.json.bad` que houver ao lado; quando o login troca a conta por
  outra, a pasta inteira sai na hora. O `labels.json.bad` é uma cópia de
  resgate: não acompanha o que muda depois (etiqueta tirada, mensagem
  apagada) e fica até a conta sair ou trocar. Arquivo de
  versão mais nova não é lido nem regravado; o ilegível é posto de lado
  (R11). Entradas inválidas (conversa fora do formato, sem nome, sem
  mensagem, repetidas) são ignoradas, com os mesmos limites de quem grava.
  Fora do backup, da sincronização e do diagnóstico.
- **Comandos e permissões:** `talk_labels(id)`, `talk_label_set(id, room,
  roomName, name, note, msg)` e `talk_label_remove(id, room, msg)` em
  `COMMANDS`, capability `default`, `api.ts` e mock; os três devolvem a
  lista inteira. A cópia da mensagem vem da tela (a janela do app, que já
  mostra a mensagem) e o backend impõe formato e limites; numa etiqueta que
  já existe, `talk_label_set` muda só o nome e a anotação.
- **Concorrência:** um mutex próprio (`TalkLabels`) cobre a leitura, a
  mudança e a gravação; a conta (sessão, servidor, usuário) é lida do
  `AppState` dentro dele, por um instante, e conferida de novo depois de
  gravar: se a conta saiu ou mudou no meio, o que foi gravado é apagado
  (só bloquear o app no meio não conta: o gravado fica).
  Quem limpa (sair, remover, PIN) nunca pega esse mutex com o
  `AppState::lock()` na mão (a ordem é sempre `TalkLabels` → `AppState`). `seen` roda depois da resposta da rede, fora
  de qualquer lock do estado, e só toca o livro se a conta ainda for a da
  resposta.
- **Segurança e privacidade:** a cópia fica na pasta da sessão da conta,
  com o bloqueio do app (R9); respeita o apagar do servidor quando o Papeo
  fica sabendo (R6); a conversa e a mensagem só no formato do Talk (token e
  número), e nada delas vira caminho de arquivo. O nome, a anotação e a
  cópia são mostrados como texto.
- **Plataformas:** igual nas duas.

## Tarefas

1. [x] Armazenamento e o que o servidor diz das mensagens (R1, R5, R6, R8,
   R11) — testes em `papeo-core` (`talk_labels::tests`).
2. [x] Comandos, ACL, memória por conta e limpezas (R1, R7, R9) —
   `tests/capabilities.test.mjs` (só a consistência; as guardas de conta
   de `src-tauri/src/talk_labels.rs` não têm teste próprio).
3. [x] Interface e mock (R1–R4, R10) — `tests/talk-labels.test.mjs`; mock
   no navegador.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R2 | `label_keeps_its_date_name_and_copy` (nome numa linha e cortado em 40, anotação em 500, a data e a cópia não mudam ao editar, grava e relê igual, tirar; no mesmo segundo, a posta depois vem antes); `tests/talk-labels.test.mjs` (marcas da conversa, a cópia que vai ao backend); mock no navegador ("Etiquetar" nas ações, o diálogo mostra a mensagem e o que é guardado, foco no nome, sem nome não salva, sugestão do nome já usado, aviso, marca com nome e data de hoje e a anotação na dica, o clique na marca muda e tira, Enter na marca; claro e escuro) | não verificado no app | testes no Windows; não verificado no app |
| R3 | `tests/talk-labels.test.mjs` (formato da lista: nome da conversa de agora ou o guardado, a dois não repete quem enviou, arquivo com e sem legenda, apagada; nomes sem repetir; filtro por nome, por conversa, pela conversa e pelo nome do arquivo); mock no navegador (lista vazia com o texto do Talk, ordem, conversa, autor, data da mensagem, arquivos, anotação, busca, filtro por nome, "Só desta conversa" só com conversa aberta; Esc fecha; 1280×800 e 960×600, claro e escuro, inglês) | não verificado no app | não verificado no app |
| R4 | mock no navegador (o clique fecha a lista e destaca a mensagem; mensagem de um bloco anterior é carregada e destacada, com a marca; conversa fora da lista e mensagem apagada mostram a cópia com o aviso, sem "Abrir na conversa"). Sem teste: mensagem além dos 20 blocos, sem conexão, e o pedido feito com outro salto em curso | não verificado no app | não verificado no app |
| R5 | `label_keeps_its_date_name_and_copy` (texto com quebras e sem controles, até 4.000; nomes de arquivo numa linha, até 200 cada; "apagada" não vem da tela); `limits_and_what_cannot_be_labelled`; mock (a cópia mostra etiqueta, conversa, autor, arquivos e texto) | não verificado no app | testes no Windows; não verificado no app |
| R6 | `the_server_tells_what_was_edited_and_deleted` (`comment_deleted`, `deleted` na mensagem respondida, alvo de `message_deleted` e de `message_edited`, arquivo, linha do sistema e resposta sem texto ignoradas; a apagada perde texto e arquivos e fica com nome, anotação e data; outra conversa não muda; a apagada não volta; repetir a resposta não regrava); mock (a apagada aparece na lista sem o conteúdo). Sem teste: `talk_labels::seen` dentro de `talk::messages` e `talk::wait`, e o formato real da resposta de um Nextcloud | não verificado | não verificado |
| R7 | `another_account_does_not_see_the_labels` (a mesma conta relê; outro usuário ou arquivo sem dono não vê e o arquivo sai do disco, com o `.bad`); mock (desconectar com etiquetas avisa e não sai sozinho). Sem teste: `forget` ao desconectar, `account_changed` no login, a conferência depois de gravar (`with_book`), remover a conta e "Esqueci o PIN" (a pasta da sessão sai, como antes) | não verificado | não verificado |
| R8, R10 | `limits_and_what_cannot_be_labelled` (conversa fora do formato e número inválido recusados; a 501ª recusada, mudar uma existente continua valendo); `tests/talk-labels.test.mjs` (`canLabel`). Sem teste: linha do sistema na tela (o mock não tem) | não verificado no app | testes no Windows; não verificado no app |
| R9 | leitura do código (`ensure_unlocked` nos três comandos e `ctx` com o app bloqueado). Sem teste | não verificado | não verificado |
| R11 | `a_newer_or_broken_file_is_not_written_over` (versão mais nova intocada, etiqueta nova e tirar recusados, `sync` não mexe; ilegível posto de lado e a conta segue; entradas inválidas, repetidas ou malformadas ignoradas sem derrubar as outras, com os limites de quem grava, e o arquivo como estava guardado ao lado). Sem teste: arquivo preso que não pode ser lido ou posto de lado | — | testes no Windows |
