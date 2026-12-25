# 40 — Não lidas por pasta e conversas agrupadas

- **Estado:** implementada (conferência no app nativo pendente)
- **Versão:** 0.23.0
- **Relacionadas:** 09 (e-mail), 27 (lista rápida), 28 (leitor completo),
  25 (contatos e pastas), 38 (leitor fiel)

## Problema

No leitor de e-mail do Papeo (contas com IMAP), a lista de pastas não diz
quantas mensagens não lidas cada pasta tem: só o contador da conta (Caixa de
Entrada, vindo do vigia) aparece. Quem recebe lista de e-mail, boletim ou
resposta em cadeia precisa abrir pasta por pasta. Além disso, uma conversa
de 12 respostas ocupa 12 linhas na lista, uma por mensagem.

A spec 28 deixou os dois fora porque "pesam": contar por pasta custa um
comando por pasta no servidor, e agrupar exige cabeçalhos que a lista não
baixa hoje. Esta especificação propõe versões com custo limitado.

## Fora do escopo

- Agrupar mensagens de pastas diferentes (a resposta enviada em Enviados
  não entra na conversa da Caixa de Entrada nesta versão).
- Agrupar resultados de busca ou de filtro (ficam planos, como hoje).
- Comando `THREAD` do IMAP (RFC 5256) e `SORT`: nem todo servidor tem, e
  a ordem dele não combina com a rolagem por UID da spec 27.
- Contador por pasta no ícone da bandeja ou no Início (o contador de conta
  da spec 09 continua como está).
- Não lidas de pasta em contas pelo site (sem leitor).

## Requisitos

### Não lidas por pasta

- **R1.** Quando a lista de pastas do leitor aparecer, o Papeo deve mostrar
  ao lado de cada pasta o número de mensagens não lidas, quando for maior
  que zero e a pasta não for Lixeira, Rascunhos nem "Todos os e-mails"
  (papel `all`).
- **R2.** O Papeo deve obter os números com um comando só (`LIST` com
  `RETURN (STATUS (UNSEEN))`) quando o servidor anunciar `LIST-STATUS`; sem
  isso, com `STATUS "pasta" (UNSEEN)` por pasta, no máximo 12 pastas por
  rodada e 3 s por rodada. As pastas que ficarem de fora entram na rodada
  seguinte, em rodízio.
- **R3.** O Papeo deve atualizar os números ao abrir o leitor, depois de
  carregar a lista da pasta, e a cada 5 min enquanto o leitor da conta
  estiver à vista e o app desbloqueado, com no mínimo 30 s entre duas
  rodadas da mesma conta (trocar de pasta várias vezes não repete a
  rodada; nesse meio tempo valem os ajustes locais de R4). Com o leitor escondido, a conta
  hibernada ou o app bloqueado, o Papeo não deve contar.
- **R4.** Quando a pessoa marcar mensagens como lidas ou não lidas, mover,
  arquivar ou excluir na pasta aberta, o Papeo deve ajustar o número da
  pasta (e o da pasta de destino, se houver) na hora, sem pedir ao servidor;
  a rodada seguinte corrige qualquer diferença.
- **R5.** Onde a conta for Gmail e a opção "Caixa de Entrada inteira" estiver
  desligada, o número da Caixa de Entrada deve ser o mesmo do contador da
  conta (só a aba Principal, spec 09 R8), não o `UNSEEN` da pasta.
- **R6.** Se a consulta falhar ou o servidor recusar `STATUS`, então o Papeo
  não deve mostrar erro nem número daquela pasta; a lista de pastas e a de
  mensagens continuam funcionando.
- **R7.** O Papeo deve guardar o último número de cada pasta junto das
  pastas da lista guardada (spec 27), para aparecer na hora ao abrir o
  leitor, e trocá-lo pelo do servidor na primeira rodada.
- **R8.** A rodada deve usar a conexão de leitura existente sem atrasar uma
  ação da pessoa: cada rodada é um pedido curto (R2) e a ação que chegar
  espera, no máximo, o fim do comando em curso.

### Conversas

- **R9.** Onde "Agrupar em conversas" estiver ligado, o Papeo deve mostrar na
  lista de uma pasta (sem busca nem filtro) uma linha por conversa: remetente
  e assunto da mensagem mais nova, quantidade de mensagens, negrito se alguma
  não foi lida e clipe se alguma tem anexo.
- **R10.** O Papeo deve juntar duas mensagens na mesma conversa, nesta ordem:
  (a) no Gmail com `X-GM-EXT-1`, o mesmo `X-GM-THRID`; (b) nos demais
  servidores, quando o `Message-ID` de uma aparece no `In-Reply-To` ou no
  `References` da outra, direta ou por uma cadeia de mensagens carregadas;
  (c) sem nenhum desses cabeçalhos, o mesmo assunto sem prefixos de resposta
  (`Re:`, `RES:`, `AW:` e semelhantes), com os mesmos participantes
  identificáveis depois de excluir os endereços próprios, sem juntar
  encaminhamentos por assunto (spec 62) e com data até 30
  dias depois da primeira mensagem da conversa (a janela não encadeia de
  mensagem em mensagem: um assunto repetido todo mês não vira uma conversa
  só).
- **R11.** O Papeo deve agrupar só as mensagens já carregadas da pasta aberta;
  carregar a leva seguinte (spec 27, R5) deve atualizar a conversa já
  mostrada sem pular a rolagem nem repetir mensagem.
- **R12.** Quando a pessoa clicar numa linha com mais de uma mensagem, o
  Papeo deve expandi-la numa lista das mensagens (mais nova primeiro); abrir
  uma delas segue o fluxo normal de abrir mensagem (UID e geração). Teclado:
  setas e Enter, `Esc` recolhe.
- **R13.** Quando a pessoa agir (arquivar, spam, excluir, mover, lida/não
  lida, estrela) sobre uma linha de conversa selecionada, o Papeo deve aplicá-la
  a todas as mensagens carregadas da conversa, num comando só por UID,
  com a geração da lista (spec 09 R15). Excluir uma seleção com mais de uma
  mensagem em que alguma seja de conversa (uma conversa inteira ou várias)
  deve pedir confirmação.
- **R14.** Onde "Agrupar em conversas" estiver desligado (padrão), o Papeo
  deve mostrar a lista plana de hoje, sem baixar os cabeçalhos extras (R16).
- **R15.** Enquanto houver busca ou filtro rápido ativo, o Papeo deve mostrar
  a lista plana, mesmo com o agrupamento ligado.
- **R16.** Onde o agrupamento estiver ligado, o Papeo deve pedir
  `MESSAGE-ID IN-REPLY-TO REFERENCES` (e `X-GM-THRID` no Gmail) no mesmo
  `FETCH` que já traz a lista, sem comando novo nem corpo adicional;
  `References` é lido até 2 KB e 40 ids, o resto é ignorado.
- **R17.** Se uma lista guardada (spec 27) ou uma mensagem não tiver os campos
  novos, então o Papeo deve mostrá-la sem agrupar até a primeira lista nova
  do servidor, sem erro e sem apagar o arquivo.
- **R18.** Quando a geração (UIDVALIDITY) da pasta mudar, o Papeo deve
  descartar os grupos junto com a lista (spec 09 R15): o `X-GM-THRID` e os
  UIDs de outra geração nunca se misturam.
- **R19.** Os textos novos (rótulos, avisos, dicas de teclado) devem existir em
  português e em inglês.

## Perguntas

Respondidas pelo Ygor em 2026-12-02: valem as recomendações, salvo
decisão anotada no item.

- [x] O agrupamento vem ligado ou desligado? Muda o formato da lista para
  todos. **Recomendação:** desligado no primeiro lançamento (R14); decide-se
  depois de uso real e, se for bem aceito, liga por padrão.
- [x] Onde fica a opção "Agrupar em conversas"? **Recomendação:**
  `Settings.mail_threads` (booleano, padrão `false`), global, em
  Preferências > E-mail e também num item do menu da lista; entra no backup
  e na sincronização como as outras preferências. A alternativa
  (`localStorage`, como as imagens confiáveis da spec 28) é mais simples,
  mas a opção se perde ao trocar de computador.
- [x] O contador de pasta aparece também em Rascunhos e Lixeira?
  **Recomendação:** não (R1): rascunho nunca está "não lido" e na Lixeira o
  número só atrapalha.
- [x] A regra por assunto (R10 c) fica? Ela junta mensagens sem `References`
  (alguns webmails e listas) mas pode juntar "Fatura" de meses diferentes.
  **Recomendação:** ficar, com a janela de 30 dias e só quando a mensagem
  não tem `In-Reply-To` nem `References`; assunto vazio nunca agrupa.
- [x] Rodar `STATUS` a cada 5 min é aceitável para o servidor e para a
  bateria? **Recomendação:** sim com `LIST-STATUS` (1 comando); sem ele, 5 min
  e 12 pastas por rodada, e a rodada pula se a conexão de leitura estiver
  ocupada. Conferir com Hostinger e Outlook reais.
- [x] Conversa deve incluir o que está em Enviados? **Recomendação:** não
  nesta versão (exigiria outra pasta e outra geração); fica como evolução.
- [x] Mensagens "não carregadas" de uma conversa (além da rolagem) devem ser
  buscadas ao expandir? **Recomendação:** não; mostrar "mais mensagens desta
  conversa ao rolar a lista" evita um `SEARCH HEADER` por clique.

## Design

- **Módulos:**
  - `crates/papeo-core/src/mailbox.rs`: `Folder` ganha `unseen:
    Option<u32>`; `Summary` ganha `message_id`, `in_reply_to`, `references`
    (lista) e `thread` (`Option<String>`); `fetch_summaries` acrescenta os
    cabeçalhos ao `HEADER.FIELDS` e, no Gmail, `X-GM-THRID` (só se
    `self.gmail && has_cap("X-GM-EXT-1")`, como em `search`); novo
    `Reader::folder_counts(&mut self, budget)` com `LIST-STATUS` ou
    `STATUS`, rodízio de 12 pastas. `parse_list` e o leitor de `FETCH` leem
    o `LIST-STATUS` e o `X-GM-THRID`.
  - `src/lib/mail/threads.ts` (novo, puro e testável em Node):
    `group(messages, validity) -> MailThread[]` (união por cadeia de ids,
    `X-GM-THRID` e assunto normalizado), `normalizeSubject`. *Mudança na
    implementação (2026-12-02):* a versão anterior desta spec punha o
    agrupamento em `crates/papeo-core/src/mail_threads.rs`; mas o que se
    agrupa é a lista da tela, feita de várias levas (R11), e levar todas ao
    backend a cada rolagem seria uma ida e volta sem ganho. O núcleo só lê
    os cabeçalhos; os testes do agrupamento ficam em
    `tests/mail-threads.test.mjs` com os mesmos nomes da Tarefa 5.
  - `src-tauri/src/mailbox.rs`: comando `folder_counts(app, id)` ao lado de
    `folders`/`list`, por `with_reader` dentro de `blocking` (`spawn_blocking`);
    o Gmail usa o valor de `MailLive.unread` para a Caixa de Entrada (R5).
  - `src-tauri/src/mail_cache.rs`: `put_folders` já guarda `Folder`; o
    número novo vai junto, sem função nova.
  - `src/lib/MailReader.svelte`: números na lista de pastas, temporizador de
    5 min (limpo ao esconder/desmontar, parado bloqueado), agrupamento da
    `messages` carregada (`$derived`), linha de conversa expansível, ações
    sobre a conversa reaproveitando `picked` (seleção da spec 28 R4).
    Teclado e ARIA (`role="treeitem"`/`aria-expanded`) na linha de conversa.
  - `src/lib/api.ts` (tipos `MailFolder.unseen`, `MailSummary` novos campos,
    `mailFolderCounts`) e `src/lib/devMock.ts` (demo com não lidas e uma
    conversa de 3 mensagens).
- **Custo (respeita a análise da spec 28):** o contador usa 1 comando
  (`LIST-STATUS`) ou até 12 `STATUS` curtos a cada 5 min, e só com o leitor
  à vista. O agrupamento não adiciona comando: só pede mais cabeçalhos
  (cerca de 200 a 400 bytes por mensagem) no `FETCH` da lista, e só com a
  opção ligada. Nada de `THREAD`, `SORT` nem `SEARCH` extra.
- **Dados persistidos:** `mail-cache/<id>.json` (spec 27) continua em
  `version` 1: os campos novos de `Folder` e `Summary` entram com
  `#[serde(default)]` (arquivo antigo lê `unseen: None` e sem ids de
  conversa; arquivo novo lido por versão antiga é aceito porque campos
  desconhecidos são ignorados, e as duas gravações seguem 0600, fora do
  backup e da sincronização). Teste de leitura do arquivo antigo obrigatório
  (spec 11 R8). Nova preferência `Settings.mail_threads` (`serde(default)`
  `false`; `set_preferences` aceita `mailThreads`; entra no backup e na
  sincronização). `arquitetura.md` §6 (linha do `mail-cache`) e §5.2 são
  atualizados no mesmo commit.
- **Comandos e permissões:** `mail_folder_counts(id)` novo em `COMMANDS`
  (`src-tauri/build.rs`), na capability `default` (não nas `services`),
  `api.ts` e `devMock.ts`. Exige o app desbloqueado, como `mail_cached`.
  Nenhum comando de ação muda: as ações sobre a conversa usam os
  `mail_move`, `mail_delete`, `mail_set_flag` existentes com a lista de UIDs
  e a `validity`.
- **Concorrência:** tudo em `spawn_blocking` na conexão de leitura
  (`with_reader`); nada de `AppState::lock()` durante a rodada. A leitura do
  contador do Gmail (`MailLive.unread`) pega o lock do estado só por um
  instante, depois de soltar o da conexão. O temporizador vive na interface;
  não há worker novo no backend.
- **Segurança e privacidade:** `Message-ID`/`References` ficam só na memória
  da interface e no `mail-cache` cifrado (specs 27 e 62). Nenhum dado novo vai à rede além dos cabeçalhos
  pedidos ao próprio servidor. O `thread` do Gmail é só um número do
  servidor, tratado como texto; os ids de cabeçalho são limitados (R16) e
  nunca viram HTML nem rótulo de arquivo.
- **Plataformas:** iguais.

## Tarefas

1. [x] Leitura de `LIST-STATUS`/`STATUS` e `folder_counts` com rodízio e
   orçamento (R1, R2, R6, R8) — testes `folder_counts_uses_list_status`,
   `folder_counts_rotates_twelve_at_a_time`, `status_refusal_is_silent`
   (servidor IMAP falso).
2. [x] `Folder.unseen` e arquivo antigo (R7, R17) — teste
   `old_cache_without_counts_is_read`.
3. [x] Contador do Gmail igual ao da conta (R5) — teste `gmail_inbox_uses_account_count`.
4. [x] Cabeçalhos de conversa no `FETCH` e leitura do `X-GM-THRID` (R16) —
   testes `fetch_asks_thread_headers_only_when_enabled`,
   `reads_gm_thrid`, `references_are_limited`.
5. [x] `group` em `src/lib/mail/threads.ts` (R10, R11, R18) — testes `groups_by_references_chain`,
   `groups_by_gm_thrid`, `groups_by_subject_within_30_days`,
   `empty_subject_never_groups`, `new_generation_drops_groups`.
6. [x] `mail_folder_counts` em `COMMANDS`, capability, `api.ts`, `devMock.ts`
   — `capabilities.test.mjs` e `pnpm check`.
7. [x] Números nas pastas, temporizador, ajuste local (R3, R4) — conferência no
   navegador (`?demo`, 1280×800 e 390×844, claro e escuro) e no app.
8. [x] Linha de conversa, expandir, teclado, ações em grupo (R9, R12–R15) —
   conferência no navegador e no app; teste do agrupamento no núcleo.
9. [x] Preferência `mail_threads` (R14) — teste `mail_threads_defaults_to_false`.
10. [x] Textos pt/en (R19) — catálogos em `src/lib/i18n/en/` e
    `crates/papeo-core/src/i18n/en_*.rs`.
11. [x] Atualizar `sdd/arquitetura.md` (§5.2, §6, §7.1) e a tabela abaixo.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | Contador ao lado da pasta, só > 0 e fora de Lixeira/Rascunhos/Todos (`unseenOf`, `counts_unseen`); `folder_counts_uses_list_status` (Lixeira sem número); navegador `?demo`: Caixa de Entrada 4, Projetos 2, Lixeira e Rascunhos sem número | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R2 | `folder_counts_uses_list_status`, `folder_counts_rotates_twelve_at_a_time` (12 por rodada, a seguinte continua do 13º), orçamento de 3 s (`COUNT_BUDGET`) | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R3 | Rodada depois da primeira lista e de trocar de pasta, e `setInterval` de 5 min só com o leitor montado (só desbloqueado e à vista) e a página visível; no mínimo 30 s por conta (`folder_counts_wait_thirty_seconds`; antes disso o comando devolve `null`; rodada que não roda, por conexão ocupada ou erro, não gasta a janela: autoteste derruba a conexão na 1ª rodada e a seguinte roda na hora, 2026-12-06); não verificado no app nativo | não verificado | testes do núcleo e Node no Windows; autoteste no Windows; app nativo não verificado |
| R4 | `bump` em abrir, lida/não lida, mover, arquivar, excluir e marcar todas; navegador `?demo`: abrir a não lida da conversa baixou a Caixa de Entrada de 4 para 3 | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R5 | `gmail_inbox_uses_account_count` (núcleo) e `gmail_inbox` no backend (lê `MailLive.unread` com o vigia em `Ok`); não verificado com Gmail real | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R6 | `status_refusal_is_silent` (NO na pasta: sem número, sem erro); a tela ignora erro da rodada | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R7 | `old_cache_without_counts_is_read` (número vai e volta, `set_folders` mantém o guardado até a rodada, `set_counts` vale como vier) | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R8 | Rodada por `with_reader_idle` (`try_lock`: conexão ocupada, a rodada pula e devolve `null`); cada rodada é 1 `LIST-STATUS` ou até 12 `STATUS` curtos | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R9 | Linha de conversa com remetente/assunto da mais nova, número, negrito e clipe (`MailList.svelte`); navegador `?demo`: conversa de 3 | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R10 | `tests/mail-threads.test.mjs`: `groups_by_gm_thrid`, `groups_by_references_chain`, `groups_by_subject_within_30_days`, `subject_window_from_first`, `empty_subject_never_groups` | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R11 | `tests/mail-threads.test.mjs` (mais levas: a ordem fica, sem repetir) | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R12 | Clique expande/recolhe (`aria-expanded`); setas, Enter, `Esc` (`threadKey`); navegador `?demo`: Enter expande, `Esc` recolhe, seta abre a mensagem filha | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R13 | Clique na conversa escolhe todas as mensagens (`picked`) e as ações em grupo usam os comandos por UID com a geração; excluir uma ou várias conversas pede confirmação (`pickedThreads`; navegador: "Clique de novo para excluir a conversa inteira"; conversa de 3 mais uma mensagem com Ctrl: "Click again to delete the 4 messages" e o segundo Enter moveu as 4, 1280×800 e 390×844 claro) | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R14 | `mail_threads_defaults_to_false`; `fetch_asks_thread_headers_only_when_enabled` | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R15 | `threads` só sem busca e com filtro "Todas" (`MailReader.svelte`) | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R16 | `fetch_asks_thread_headers_only_when_enabled`, `reads_gm_thrid`, `references_are_limited` | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R17 | `old_cache_without_counts_is_read`; `tests/mail-threads.test.mjs` (lista sem os campos novos fica plana) | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R18 | `new_generation_drops_groups` (chave e expansão levam a geração) | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
| R19 | `tests/i18n.test.mjs` (frases novas em `src/lib/i18n/en/mail.ts`) | não verificado | testes do núcleo e Node no Windows; app nativo não verificado |
