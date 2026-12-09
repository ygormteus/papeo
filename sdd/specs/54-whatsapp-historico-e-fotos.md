# 54 — Mensagens antigas do celular e fotos no leitor do WhatsApp

- **Estado:** aprovada (Ygor, 2026-12-09: "Pode seguir com a opção (a),
  deixando ela como padrão e ter a opção [de] o usuário [...] aumentar"; e
  a foto "abrir na tela, estilo como é no WhatsApp web")
- **Versão:** 0.28.0
- **Relacionadas:** 52 (WhatsApp pelo leitor; R12, R16, R19, R28), 05
  (bloqueio)

## Problema

No leitor, rolar até o começo de uma conversa para nas mensagens guardadas
no computador: a primeira sincronização traz só as recentes, e as mais
antigas ficam no celular, sem jeito de buscar ("Só as mensagens guardadas
neste computador aparecem aqui"). No WhatsApp Web, rolar para cima vai
trazendo as antigas. E clicar numa foto abre outra janela, em vez de
mostrá-la por cima da conversa.

## Fora do escopo

- Vídeo, figurinha e documento no visualizador (vídeo continua tocando na
  conversa, R40 da spec 52; o resto como hoje).
- Zoom, girar e editar a foto.
- Mensagens antigas em canais, status e comunidades.
- Guardar uma conversa sem limite ou baixar o histórico inteiro de uma vez.

## Requisitos

### Mensagens antigas do celular

- **R1.** Quando a pessoa rolar até o começo das mensagens guardadas de uma
  conversa (fora da busca e de **Favoritas**), o leitor deve pedir ao
  celular as 50 mensagens anteriores à mais antiga que tem e mostrá-las
  acima, sem mudar o trecho que a pessoa está lendo.
- **R2.** Enquanto o pedido estiver em curso, o topo deve mostrar
  "Carregando mensagens do celular…"; um pedido por conversa por vez.
- **R3.** Se o celular não responder em 30 s (desligado ou sem internet), o
  topo deve mostrar "O celular não respondeu." com **Tentar de novo**; o
  leitor não repete sozinho.
- **R4.** Se o celular responder sem nada mais antigo (lote vazio ou
  marcado como o fim), o topo deve mostrar "Não há mensagens mais antigas
  no celular." e não pedir de novo nessa conversa enquanto o app estiver
  aberto. Um lote só com mensagens que já estavam aqui não é o fim.
- **R5.** As mensagens que chegam assim entram no computador enquanto a
  conversa estiver abaixo do limite dela (500, ou 10.000 com R7); as que
  passam do limite ficam só na memória enquanto o app estiver aberto (no
  máximo 5.000 por conversa) e voltam pedindo de novo depois. Limpar ou
  apagar a conversa tira também as da memória; apagar para todos, apagar
  para mim e favoritar valem para elas (a favorita só na memória some ao
  fechar o app).
- **R6.** Mensagens que chegam assim não avisam, não contam como não lidas e
  não mudam a ordem das conversas, a prévia, o nome nem o silêncio da
  conversa. Com o app bloqueado ou a conversa trancada fechada, nada é
  pedido.

### Guardar mais de uma conversa

- **R7.** Nos dados da conversa, **Guardar até 10.000 mensagens neste
  computador** (desligado por padrão): ligado, o limite dessa conversa passa
  de 500 para 10.000 (as mais antigas além disso saem) e as que estavam só
  na memória passam ao disco até o limite.
- **R8.** Desligar deve perguntar antes, porque as mensagens além das 500
  mais recentes saem do computador (continuam no celular); confirmado, elas
  saem do disco.
- **R9.** A escolha é por conversa e fica no `chats.json` da conta: sai com
  a conta e fica fora do backup, da sincronização e do diagnóstico (como
  R16 da spec 52).

### Fotos

- **R10.** Clicar numa foto da conversa deve abri-la por cima da conversa,
  dentro do leitor, ajustada à área, com quem mandou, data e hora e a
  legenda. Esc, **Fechar** ou um clique fora da foto fecham, e o foco volta
  à foto clicada.
- **R11.** As setas ← e → (teclado e botões) devem passar para a foto
  anterior ou a seguinte entre as mensagens carregadas da conversa; na
  ponta, o botão fica desabilitado. Com uma foto só, não há setas.
- **R12.** O visualizador deve ter **Salvar em Downloads** e **Abrir no app
  do sistema** (o comportamento anterior do clique).
- **R13.** Enquanto a foto em tamanho cheio carrega, o visualizador deve
  mostrar a miniatura com um indicador; se falhar, mostra o erro e mantém
  **Abrir no app do sistema**. Foto de visualização única segue a spec 52
  (não abre).

## Perguntas

- [ ] P1. O celular responde ao pedido de mensagens antigas (o mesmo do
  WhatsApp Web) com o leitor vinculado como aparelho? Quanto demora?
  (Ygor, com conta real.)

## Design

- **Módulos:**
  - `crates/papeo-whatsapp/src/session.rs`: `Session::fetch_older(chat,
    anchor)` chama `Client::fetch_message_history` (id, `from_me` e hora
    da mais antiga; 50). O lote que volta é um `Event::HistorySync` com
    `sync_type` `ON_DEMAND`; `event::history` marca `History.on_demand`.
  - `crates/papeo-whatsapp/src/store.rs`: `Chat.keep_more` (R7);
    `cap(chat)` no lugar de `MSGS_MAX` onde a lista corta; `older`
    (só na memória: as que passam do limite, R5); `oldest(chat)` (a âncora
    do pedido, olhando também a memória); `apply_older(chat, msgs)` só
    acrescenta mensagens (sem não lidas, ordem, prévia, nome ou silêncio;
    R6) e devolve quantas entraram; `messages` pagina o disco e depois a
    memória; `set_keep_more`.
  - `src-tauri/src/whatsapp.rs`: comandos `wa_older(id, chat)` e
    `wa_keep_more(id, chat, on)`; o lote sob demanda vai ao
    `apply_older` de cada conversa e emite `papeo://wa-older` (`{id,
    chat, added, received, noMore}`: `received` é o lote todo, `added` só
    as novas) à janela principal e ao leitor em janela separada. Um lote
    sob demanda sem conversa nenhuma não emite nada: a tela fica em "O
    celular não respondeu." depois de 30 s.
  - Ordem na loja: a memória fica sempre antes do disco. Com antigas na
    memória, o corte do disco passa as que saem para a memória (sem
    buraco); juntar a conversa do LID com a do número descarta a memória
    das duas.
  - Tela: `WhatsAppReader.svelte` (topo da conversa: carregando, sem
    resposta com **Tentar de novo**, sem mais antigas; prazo de 30 s;
    opção nos dados da conversa com a confirmação de R8) e
    `src/lib/whatsapp/PhotoViewer.svelte` (R10–R13).
  - `api.ts`, `whatsapp/mock.ts` (o "celular" do mock responde com
    mensagens fictícias mais antigas, até acabar; `?celular=mudo` não
    responde).
- **Dados persistidos:** `keepMore` na conversa do `chats.json`
  (`serde(default)`, fora quando falso); uma versão antiga ignora o campo
  e volta a cortar em 500 ao gravar a conversa. Nada novo no backup.
- **Comandos e permissões:** `wa_older` e `wa_keep_more` em `COMMANDS`
  (`build.rs`), só na capability `default`, nunca em `services`; `api.ts`,
  `whatsapp/mock.ts`, `permissions/autogenerated`, `arquitetura.md`.
- **Concorrência:** o pedido lê a âncora com o guarda da loja e solta antes
  do `.await` na biblioteca; ordem `lock_accounts` e depois `lock_store`;
  nenhum guarda atravessa `.await`.
- **Segurança e privacidade:** nenhum site remoto chama os comandos novos;
  com o app bloqueado ou a conversa trancada fechada, `wa_older` recusa
  (R6). As mensagens antigas só existem na pasta da conta e na memória.
- **Plataformas:** iguais.

## Tarefas

1. [x] Sessão e evento sob demanda (R1, R5) — teste do `event::history`
   com `ON_DEMAND`.
2. [x] Loja: limite por conversa, memória, `apply_older`, `oldest`,
   páginas (R5–R9) — testes da loja.
3. [x] Comandos, evento e mock (R1–R4, R6–R8).
4. [x] Tela do topo e opção nos dados da conversa (R1–R4, R7, R8).
5. [x] Visualizador de fotos (R10–R13).
6. [x] Revisão, matriz visual e verificação.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R2 | mock no Chromium: no topo das guardadas sai um pedido só, "Carregando mensagens do celular…", 50 antigas entram acima sem o trecho lido pular (±4 px); conversa curta pede ao abrir; teste `event::on_demand_history_is_marked_and_says_when_nothing_is_left` | clippy cruzado | mock; conta real não verificada (P1) |
| R3 | mock `?celular=mudo`: 30 s → "O celular não respondeu." e **Tentar de novo**, sem repetir sozinho; erro do comando com **Tentar de novo** | clippy cruzado | mock |
| R4 | mock: 120 antigas em 3 lotes, depois "Não há mensagens mais antigas no celular." sem botão; trocar de conversa e voltar não pede de novo | clippy cruzado | mock |
| R5 | testes da loja: `older_messages_past_the_cap_stay_in_memory`, `trimming_the_disk_with_memory_leaves_no_gap`, `memory_messages_outlive_eviction_and_stay_before_the_disk`, `memory_messages_can_be_revoked_starred_and_deleted`, `clearing_or_deleting_the_chat_drops_memory_messages`, `old_history_after_memory_stays_in_order_without_repeats` | clippy cruzado | testes |
| R6 | testes `older_messages_come_in_without_touching_the_chat`, `older_reactions_do_not_rename_the_contact`; `wa_older` e o evento recusam/omitem com o app bloqueado e conversa trancada fechada (revisão) | clippy cruzado | testes |
| R7–R9 | teste `keep_more_moves_memory_to_disk_and_back`; mock: opção desligada por padrão, ligar sem perguntar, desligar pergunta (cancelar mantém) | clippy cruzado | mock e testes |
| R10–R12 | mock: abre por cima da conversa com nome, data e legenda; foco em **Fechar**; ←/→ e botões, ponta desabilitada e foco que fica no visualizador; Tab preso; **Salvar em Downloads** e **Abrir no app do sistema**; Esc e clique fora fecham com o foco de volta na foto; foto apagada sai da lista e a mostrada apagada fecha | clippy cruzado | mock |
| R13 | mock `?foto=lenta` (miniatura e indicador) e `?foto=falha` (erro e **Abrir no app do sistema**); visualização única sem botão | clippy cruzado | mock |
| Telas | matriz claro/escuro × 1280/390 (60/60, contraste ≥ 4,5:1, sem transbordo) e leitor em janela a 420 e janela principal a 960 (20/20); `work/visual/wa54*` | — | — |
