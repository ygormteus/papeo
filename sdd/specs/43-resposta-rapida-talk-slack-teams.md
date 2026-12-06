# 43 — Resposta rápida, conversas recentes e abrir conversa no Talk, Slack e Teams

- **Estado:** implementada (conferência no app nativo pendente; Slack e Teams desligados até a medição dos seletores)
- **Versão:** 0.23.0
- **Relacionadas:** 02 (notificações), 03 (resposta rápida), 14 (diagnóstico
  dos sites), 19 (Slack e Teams), 26 (Nextcloud Talk), 29 (leitor do Talk),
  05 (bloqueio)

## Problema

A resposta rápida (botão "Responder" da notificação, campo da mini janela e
do Início) e o "abrir conversa" das mensagens recentes só funcionam no
WhatsApp e no Telegram (`ServiceKind::supports_chat`). Quem usa Slack, Teams
ou Nextcloud Talk no trabalho precisa trazer o app para frente, achar a conta
e a conversa para uma resposta curta. As specs 19 e 26 deixaram isso de
fora de propósito, por falta de seletores medidos e de um desenho para o
Talk.

## Fora do escopo

- Discord (as regras dele proíbem automatizar contas pessoais; ver
  `ServiceKind::supports_chat`) e e-mail.
- Nextcloud aberto **pelo site** (conta sem leitor do Talk): continua sem
  resposta rápida; o Talk só responde pelo leitor/API (spec 29).
- Anexos, emojis, menções (`@`), reações e áudio na resposta rápida (como na
  spec 03).
- Responder dentro de um fio (thread) do Slack ou do Teams: a resposta vai
  sempre para a conversa principal.
- Criar conversas, canais ou chamadas.
- Corrigir seletores sozinho ou baixá-los de um servidor (como na spec 14).

## Requisitos

### Comuns

- **R1.** O Papeo deve oferecer resposta rápida (notificação nativa, mini
  janela e Início), "abrir conversa" e "Lembrar em 1 h" também para Slack,
  Microsoft Teams e Nextcloud Talk conectado ao leitor, com as regras de
  segurança da spec 03 (R3–R7) valendo para os três.
- **R2.** Enquanto a prévia das notificações for "Oculta" ou o app estiver
  bloqueado, o Papeo não deve oferecer nem aceitar resposta para essas
  contas (igual aos mensageiros de hoje), conferindo o bloqueio de novo no
  momento do clique e do envio.
- **R3.** Quando duas conversas de uma mesma conta tiverem o mesmo nome, o
  Papeo deve mantê-las como conversas recentes distintas no Talk (pelo
  `token` da sala) e, no Slack e no Teams, recusar a resposta com o aviso de
  "mais de uma conversa com esse nome" (spec 03, R4).
- **R4.** Quando a resposta for enviada, o Papeo deve gravar a mensagem nas
  recentes como "minha" e marcar a conversa como vista, como já faz no
  WhatsApp.
- **R5.** O Papeo não deve enviar o texto da resposta a nenhum destino além
  da conversa escolhida: nem outro serviço, nem outro endereço, nem log.

### Nextcloud Talk (pela API do leitor)

- **R6.** Onde a conta Talk estiver conectada ao leitor (`Service.talk`, com
  situação `Ok`), cada mensagem nova trazida pelo vigia deve entrar nas
  conversas recentes com o `token` da sala, e a conversa deve aparecer com
  "Responder".
- **R7.** Quando a pessoa responder, o Papeo deve enviar a mensagem pela API
  do Talk (a mesma do leitor), para a sala do `token` guardado, sem carregar
  a página do Nextcloud e sem acordar uma conta hibernada.
- **R8.** Se a senha de app foi recusada, falta no cofre ou o servidor está
  fora, então o Papeo deve esconder "Responder" daquela conta (com o motivo
  "reconecte o Talk") e recusar o envio, sem insistir (spec 29, R12).
- **R9.** Se o envio pela API falhar, então o Papeo deve devolver o texto ao
  campo e mostrar o erro; se não houver resposta em 40 s, deve avisar que o
  resultado é incerto e não tentar de novo (spec 03, R5).
- **R10.** Quando a pessoa pedir "abrir conversa" de uma mensagem do Talk, o
  Papeo deve abrir o leitor na sala exata, pelo `token` (evento
  `papeo://talk-reveal`), e não pela busca do site.

### Slack e Teams (pelo site)

- **R11.** Onde a conta for Slack ou Teams (qualquer endereço aceito por
  `same_site`, inclusive `teams.live.com` e `teams.cloud.microsoft`), o
  Papeo deve abrir a conversa exata no site, conferir o nome no cabeçalho,
  escrever no campo da própria conversa e enviar, pelo mesmo fluxo
  `__papeoReply`/`__papeoReplyStatus` do WhatsApp (spec 03, R3).
- **R12.** Se houver um rascunho no campo, se o nome do cabeçalho não for o
  pedido, se o campo achado for o de um fio (painel lateral de thread) ou se
  a conversa for ambígua, então o Papeo não deve escrever nada e deve
  avisar o motivo.
- **R13.** Se a conta estiver desconectada (tela de login da spec 19, R4),
  então o Papeo deve esconder "Responder" e recusar o envio.
- **R14.** O Papeo deve avaliar, em cada conta Slack e Teams carregada, os
  pontos de apoio lista de conversas, busca, cabeçalho e campo de texto
  (spec 14, R1), enviando-os no `service_status.probes` existente.
- **R15.** Quando o cabeçalho, o campo de texto ou a busca continuarem
  ausentes pelas regras da spec 14 (R3: 10 min, 3 relatórios, campo em 3
  conversas), o Papeo deve esconder "Responder" daquela conta e recusar
  resposta rápida; quando o ponto voltar, "Responder" volta.
- **R16.** Se a página aberta na conta não for do próprio site, então o
  Papeo não deve entregar o texto (spec 03, R7); o Slack e o Teams só
  recebem o pedido na webview `svc-*` da própria conta.
- **R17.** Se o nome da notificação do Slack ou do Teams não for o nome da
  conversa que aparece no cabeçalho (por exemplo, "Ana em #geral"), então o
  Papeo não deve oferecer "Responder" nessa notificação; a conversa continua
  abrindo ao clicar.
- **R18.** O Papeo deve mostrar, em Configurações → Sistema → Diagnóstico
  dos sites, os pontos de Slack e Teams, e o relatório copiado não deve
  levar nome de conversa, workspace, endereço nem nome da conta (spec 14,
  R4, R6).

## Perguntas

Respondidas pelo Ygor em 2026-12-02: valem as recomendações, salvo
decisão anotada no item.

- [x] **Nextcloud pelo site também?** Hoje o site usa outra estrutura (Vue).
  **Recomendação:** não nesta spec; responder só pelo leitor/API. Quem quer
  responder cria a conta no leitor (spec 29, R1).
- [x] **Teams de trabalho e pessoal têm o mesmo DOM?** Pessoal
  (`teams.live.com`) e trabalho (`teams.microsoft.com`/`.cloud.microsoft`)
  são páginas diferentes. **Recomendação:** medir nos dois antes do código;
  se os seletores divergirem, entregar primeiro só o de trabalho e manter
  o pessoal sem "Responder" (probes dizem quando).
- [x] **Título da notificação do Slack/Teams** nem sempre é o nome da
  conversa (pode ser "remetente em #canal"). **Recomendação:** registrar,
  no shim, qual nome a notificação traz medido em sites reais; só oferecer
  "Responder" quando for o nome do cabeçalho (R17), e deixar o resto para
  uma evolução.
- [x] **Talk: responder cita a mensagem?** **Recomendação:** não; a resposta
  rápida vai sem citação (`reply_to: None`).
- [x] **Talk: marcar a sala como lida ao responder?** **Recomendação:** sim,
  com `talk_read` até a última mensagem vista, como no leitor.
- [x] **Slack: canal sem permissão de escrita** (anúncios) ou conversa
  arquivada. **Recomendação:** se o campo não existe, falha com "chat sem
  campo de texto", e a regra de 3 conversas da spec 14 evita esconder
  "Responder" à toa.
- [x] **Texto das recentes do Talk** (mensagens do vigia) vem com "autor:
  texto". **Recomendação:** manter, como já vai na notificação.

- [x] **Slack e Teams sem medição (2026-12-02).** A implementação foi
  feita sem sessão logada no Slack nem no Teams. Conforme o gate da
  tarefa 1, o fluxo deles está pronto (tabelas por site, `messengerHost()`,
  recusa do campo de fio, testes com DOM falso), mas **desligado**:
  `papeo_core::SLACK_TEAMS_MEASURED = false` (fora de `supports_chat()` e
  de `probes_for`) e `SITE_REPLY_READY = { slack: false, teams: false }`
  no shim. Os seletores do shim estão marcados como "CANDIDATOS NÃO
  MEDIDOS". Ligar os dois juntos só com a tabela de medição (macOS e
  Windows, trabalho e pessoal) e conferindo R17 (nome da notificação).

## Design

- **Módulos e funções existentes tocados:**
  - `crates/papeo-core/src/service.rs`: `ServiceKind::supports_chat()`
    (hoje só `Whatsapp | Telegram`) vira a lista dos que respondem **pelo
    site**, com Slack e Teams; novo `ServiceKind::replies_by_api()`
    (`Nextcloud`) para o Talk. Quem hoje usa `supports_chat()` como
    "tem conversa" (`notify.rs`, `later`; `reply.rs`) passa a usar
    `can_chat()` = site ou API. A lista fica num só lugar (teste de
    exaustividade com todos os tipos).
  - `crates/papeo-core/src/probes.rs`: `Probe`, `probes_for(kind)`,
    `REPLY_NEEDS`, `can_reply()` ganham Slack e Teams (`list`, `search`,
    `header`, `composer`). Nada de comando novo.
  - `src-tauri/src/state.rs`: `RecentChat` ganha `key: Option<String>`
    (token da sala do Talk; `push_recent` casa por `(service_id, key)` ou,
    sem chave, por `(service_id, title)`); `RecentView` ganha
    `open: Option<String>` (o `talk:<token>` que `talk.rs` já monta em
    `OPEN_PREFIX`); `Inner::can_reply(id)` ganha o ramo do Talk (conta com
    `talk` e `inner.talk[id].status == MailStatus::Ok`, sem consultar
    `health.probes`, que só existe para sites).
  - `src-tauri/src/notify.rs`: `deliver(...)` já recebe `open` e chama
    `push_recent`; passa a repassar o token. `Target.reply` e `later`
    (linha de `supports_chat() || is_email()`) usam `can_chat()`.
  - `src-tauri/src/reply.rs`: `send(app, id, chat, text)` ganha o ramo da
    API: se a conta é Talk, não chama `ensure_loaded` nem `webview.eval`;
    resolve o `token` pelas recentes (pelo `open` recebido ou pelo
    título, nunca por texto vindo de um site), valida com
    `talk::check_token` (hoje privada; passa a `pub(crate)`), e chama o núcleo de envio de `talk.rs`
    (`send_message`, hoje comando `talk_send`; extrai-se uma função
    `async fn post_message(app, id, token, text)` compartilhada). Como
    `reply::send` é bloqueante (`spawn_blocking` em `commands::send_reply`),
    o ramo usa `tauri::async_runtime::block_on` com `tokio::time::timeout`
    de 40 s (R9). Códigos de falha novos em `failure()`:
    `talk_auth`, `talk_down`.
  - `src-tauri/src/webviews.rs::open_chat`: o ramo do Talk (prefixo
    `OPEN_PREFIX`, evento `REVEAL_EVENT`) já existe; passa a valer também
    quando a interface envia `open` das recentes (R10). O ramo dos
    mensageiros (`pending_chat`, `__papeoOpenChat`) continua igual e
    atende Slack e Teams.
  - `src-tauri/src/notification_shim.js`: as tabelas por site `SEARCH_BOX`,
    `CHAT_TITLES`, `CHAT_HEADER`, `COMPOSER`, `SEND_BUTTON`, `CHAT_OPEN`
    e `PROBES` são indexadas por `location.hostname`. Slack
    (`app.slack.com`) e Teams (`teams.microsoft.com`, `teams.live.com`,
    `teams.cloud.microsoft`) entram com uma função `messengerHost()` que
    devolve a chave `slack` ou `teams` (como `site()` já faz para
    `gmail`/`outlook`), e `messengerProbes(host)` passa a usar essa chave.
    O envio usa o fluxo atual: `__papeoOpenChat`, `__papeoReply`,
    `__papeoReplyStatus`, `__papeoReplyCancel` e o teste de rascunho
    (`textOf`). Escopo do campo: seletor preso ao compositor da conversa
    principal (R12); o do painel de fio tem seletor próprio e, se estiver
    com foco, vence o código `thread` (recusa).
  - `src/lib/api.ts` (`RecentView.canReply`, `sendReply`, `openChat`) e
    `src/lib/devMock.ts`: `RecentView.open`; mock com Talk e Slack nas
    recentes. `RecentChats.svelte`, `QuickReplies.svelte` e
    `Popover.svelte`: `sendReply(id, chat, text, open?)` e
    `openChat(id, open ?? chat, exact)`.
  - `src-tauri/src/tray.rs`: o menu da barra lista as recentes pelo par
    (serviço, conversa); com `key` o clique abre pelo token.
- **Seletores frágeis (spec 14):** nada de seletor "definitivo" nesta spec.
  A tarefa 1 mede, com a conta real (Slack e Teams de trabalho e pessoal),
  cabeçalho, campo, botão de enviar, busca e lista; entram nas constantes
  do shim e nas `PROBES`, com testes de DOM falso em
  `tests/notification-shim.test.mjs` e `tests/probes-shim.test.mjs`. A
  detecção de quebra é a do diagnóstico (R14–R15); sem seletor confirmado,
  o tipo fica fora de `supports_chat()` (gate de entrega, não de código).
  Cuidado extra: editores ricos (Quill no Slack, CKEditor no Teams)
  aceitam `execCommand("insertText")`, mas Enter pode virar quebra de
  linha; o envio confere que o campo esvaziou (como o WhatsApp) antes de
  dizer `ok`.
- **Dados persistidos:** nenhum. As recentes ficam só na memória (spec 03,
  R1); `key` e `open` não vão a disco, backup, sincronização nem
  `services.json`. Nenhum campo novo em `Settings`. Arquivos antigos: sem
  efeito.
- **Comandos e permissões:** nenhum comando novo; `send_reply` ganha o
  parâmetro opcional `open` (na implementação, `open_chat` não precisou:
  a interface passa `open ?? chat` como `query`, e o backend reconhece o
  prefixo `talk:`; pelo nome, o token sai das recentes), em `COMMANDS` (`build.rs`) e na
  capability `default`/`popover` já existentes; `api.ts` e `devMock.ts`
  atualizados. A capability `services` não muda: os sites `svc-*` só têm
  `service_notify` e `service_status` (probes só booleanos). O Talk nem
  passa por site.
- **Concorrência:** `reply::send` já roda fora da thread principal
  (`spawn_blocking`) e nunca segura `AppState::lock()` durante rede,
  `eval` ou espera de página; o ramo do Talk lê o estado num escopo curto
  (conta, `token`, `locked`) e solta antes do HTTP. O vigia do Talk
  continua com o próprio `Control`; `push_recent` com `key` ocorre dentro
  de `notify::deliver`, que já segura o lock curto.
- **Segurança e privacidade:**
  - O texto digitado só vai (a) ao próprio servidor Talk em `https:`,
    com a senha de app no cabeçalho `Authorization` (spec 29), ou (b) à
    webview da própria conta Slack/Teams, depois de `same_site`
    (inclusive os apelidos Microsoft da spec 19).
  - O `token` vem das recentes (memória do backend), não de um site;
    `check_token` valida o formato antes de virar URL.
  - Probes seguem sendo só booleanos; nenhum texto de página volta ao
    app. O nome do cabeçalho é comparado dentro da página e nunca
    devolvido.
  - Slack e Teams são sites remotos: não ganham comando novo nem
    permissão (invariante do projeto).
  - Com o app bloqueado, `RecentView` já sai vazio e `send` recusa (R2).
- **Plataformas:** iguais. O que muda é a medição dos seletores, que deve
  ser feita em WKWebView (macOS) e WebView2 (Windows).
- **i18n:** mensagens novas em português no código (`tr`/`trf`) e em inglês
  em `crates/papeo-core/src/i18n/en_app.rs` (ex.: "Reconecte o Talk para
  responder." / "Reconnect Talk to reply."; "Esse campo é de um fio, não da
  conversa." / "That box belongs to a thread, not the conversation."); o
  `tests/i18n.test.mjs` cobre.
- **Arquitetura:** atualizar `sdd/arquitetura.md` (§7.3 e §12: contrato de
  `RecentView` e `send_reply`) na entrega.

## Tarefas

1. [ ] Medir e registrar os seletores de Slack e Teams (cabeçalho, campo,
   envio, busca, lista; campo do fio) em macOS e Windows; anotar o nome
   que a notificação traz (R11, R12, R17). Prova: tabela no PR com
   capturas sem dados reais; sem ela, nada de `supports_chat()` para o tipo.
   **Pendente:** sem conta logada na implementação; Slack e Teams ficam
   desligados (ver Perguntas).
2. [x] Núcleo: `can_chat()`/`replies_by_api()`, probes de Slack e Teams
   (R14, R15) — testes em `service.rs` (todos os tipos) e `probes.rs`
   (ausência 10 min, 3 relatórios).
3. [x] Shim: tabelas por site e `messengerHost()` (R11, R12, R16) — testes
   `tests/notification-shim.test.mjs` (envio, rascunho, nome diferente,
   campo de fio) e `tests/probes-shim.test.mjs`.
4. [x] Estado: `RecentChat.key`, `RecentView.open`, `can_reply` do Talk
   (R3, R6, R8) — testes em `state.rs` (duas salas de mesmo nome, Talk com
   senha recusada).
5. [x] `reply::send` pela API do Talk e códigos de falha (R7, R9, R4, R5) —
   teste com servidor local (como `upload_body_goes_with_content_length`):
   corpo, `Authorization`, texto devolvido em erro, 40 s.
6. [x] `open_chat` pelo token (R10) — teste do evento `talk-reveal`;
   interface (`RecentChats`, `QuickReplies`, `Popover`, `tray`), `api.ts`,
   `devMock.ts`, i18n pt/en (R1, R2) — `pnpm check`, `tests/i18n.test.mjs`,
   `tests/quick-replies.test.mjs` e mock `?demo`.
7. [ ] Diagnóstico dos sites com Slack e Teams; relatório sem nomes (R18) —
   `tests/probes-shim.test.mjs` e conferência do texto copiado.
   **Pendente** com a tarefa 1 (os pontos deles só entram com a medição).
8. [x] `arquitetura.md` (§7.3, §8.4, §12). O `docs/CONTEXTO.md` não está
   versionado neste repositório; nada a atualizar aqui.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | Talk: `can_reply` (`talk_rooms_reply_by_the_api_only_while_connected`), recentes com "Responder" no mock `?demo` (resposta foi para a sala certa); "Lembrar em 1 h" pelo `can_chat()` (aviso do Talk grava o nome da sala). Slack/Teams: **pendente da medição** (desligados) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G1) |
| R2 | `talk_rooms_reply…` (bloqueado: recentes vazias); `send_talk` confere o bloqueio no lock antes da rede; notificação sem "Responder" com prévia oculta (`shows_chat`) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G3) |
| R3 | Talk: `talk_rooms_reply…` e `reply::talk_room_comes_from_the_recents` (duas salas "Equipe" pelo token; pelo nome só se único, senão "ambiguous"); mock com as duas salas. Slack/Teams: `tests/site-reply-shim.test.mjs` (nome repetido) — desligados | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G2) |
| R4 | `send_talk` grava a mensagem "minha" pela chave (`push_recent_keyed`, que marca vista) e `quick_reply` faz `chat/{token}/read` até a mensagem enviada; mock: "You: Combinado" na sala respondida | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G1) |
| R5 | `talk::quick_reply_posts_to_the_room` (corpo só `{"message": …}`, para a sala do token, `Authorization` Basic com a senha de app); nenhum log do texto; cliente só `https:` | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G1) |
| R6 | `notify::deliver` guarda `talk:<token>` como chave da recente; `RecentView.open`; teste `talk_rooms_reply…` | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G5) |
| R7 | `reply::send_talk` → `talk::quick_reply` (sem `ensure_loaded`, sem webview); teste com servidor local `quick_reply_posts_to_the_room` | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G1) |
| R8 | `can_reply` falso com `Auth`, `NoPassword`, `Offline` (teste); envio recusado com "Reconecte o Talk para responder." (`QuickFail::Auth`, teste `quick_reply_failures_are_told_apart`) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G4) |
| R9 | `quick_reply_failures_are_told_apart` (prazo → "unsure", sem nova tentativa; fora → `talk_down`); prazo de 40 s (`QUICK_TIMEOUT`); a interface mantém o texto no campo em erro (`RecentChats`) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G4) |
| R10 | `webviews::open_chat`: `talk:<token>` (ou o nome, pelo token das recentes) emite `papeo://talk-reveal`; `RecentChats` abre com `open ?? chat`; bandeja abre pelo `open` | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual G5) |
| R11 | `tests/site-reply-shim.test.mjs` com a chave ligada (Slack e os 3 endereços do Teams) — **desligado** até a medição; seletores não medidos | não verificado | não verificado |
| R12 | `tests/site-reply-shim.test.mjs` (rascunho, campo de fio → "thread", nome repetido, cabeçalho diferente) — desligado; seletores não medidos | não verificado | não verificado |
| R13 | sem mudança: conta desconectada (spec 19) já esconde "Responder" pelo diagnóstico; Slack/Teams desligados — **não verificado** | não verificado | não verificado |
| R14 | `probes_for` só com `SLACK_TEAMS_MEASURED` (teste `slack_and_teams_probes_follow_the_measurement`); shim usa `messengerProbes(messengerHost())` — **pendente da medição** | não verificado | não verificado |
| R15 | regra da spec 14 (`ProbeTracker::can_reply`) já vale para qualquer tipo em `probes_for` — **pendente da medição** | não verificado | não verificado |
| R16 | `tests/site-reply-shim.test.mjs` (outro domínio: "unsupported"); `reply::send` mantém `same_site` antes de `__papeoReply` | não verificado | não verificado |
| R17 | **não verificado**: depende de medir o nome que a notificação do Slack/Teams traz | não verificado | não verificado |
| R18 | **não verificado**: sem pontos de Slack/Teams enquanto desligados; o relatório da spec 14 continua só com booleanos | não verificado | não verificado |
