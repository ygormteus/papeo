# 53 — Chamadas do WhatsApp com o leitor

- **Estado:** em andamento (etapas 1 e 2 aprovadas pelo Ygor em 2026-12-09:
  "Sim, pode fazer as duas"; "já comece a etapa B também")
- **Versão:** 0.27.0; R17 e R19 na 0.29.1
- **Relacionadas:** 02 (notificações), 05 (bloqueio e privacidade), 12
  (hibernação), 13 (microfone nas chamadas do site), 17 (silêncio), 52
  (WhatsApp pelo leitor; R25 e R28)

## Problema

Com o WhatsApp pelo leitor (spec 52), uma chamada recebida só toca no
celular: o site, que sabe atender, fica fechado para economizar memória, e
o leitor ignora a chamada. Quem está no computador não fica sabendo que
alguém ligou, nem depois (não há "chamada perdida" na conversa). Para ligar,
o botão abre o site (spec 52, R25).

## Fora do escopo

- Chamada de vídeo e em grupo pelo leitor, links de chamada, compartilhar
  tela: vão pelo site ou pelo celular.
- Histórico completo de chamadas vindo do celular (`CallLogSync`): só as
  chamadas recebidas ou feitas com o leitor ligado.
- Toque contínuo (ringtone): o aviso toca o som de sempre uma vez.
- Duas chamadas ao mesmo tempo, esperar na linha, transferir para o celular.
- Escolher microfone e alto-falante no Papeo: valem os padrões do sistema.

## Requisitos

### Etapa 1 — aviso de chamada (ideia A)

- **R1.** Quando chegar ao leitor uma chamada tocando agora (individual ou
  em grupo, voz ou vídeo), o Papeo deve avisar "‹Nome› está ligando"
  ("Chamada de voz do WhatsApp", "Chamada de vídeo do WhatsApp", "em
  grupo") com as regras de aviso de sempre: não perturbe, conversa
  silenciada, modo, prévia escolhida e bloqueio do app. Com o site da conta
  aberto por cima do leitor, quem avisa é o site.
- **R2.** Enquanto a chamada tocar, a janela principal deve mostrar, por
  cima de qualquer tela, uma faixa com quem liga, o tipo, a conta e os
  botões **Atender** (etapa 2), **Atender pelo site** e **Recusar**, também
  com a conversa silenciada ou no não perturbe (a faixa é só visual). Clicar
  no aviso abre a conversa no leitor.
- **R3.** A faixa deve sumir quando a chamada parar de tocar: quem ligou
  desistiu, foi atendida ou recusada em outro aparelho, foi recusada ou
  atendida aqui, ou passou de 60 s.
- **R4.** **Atender pelo site** deve abrir o site da conta por cima do
  leitor (o mesmo da spec 52, R25), com "Voltar ao leitor" na barra. Se o
  site ainda não estiver vinculado, ele mostra o QR do WhatsApp Web.
- **R5.** **Recusar** deve recusar a chamada no WhatsApp: quem ligou vê
  "recusada" e os outros aparelhos param de tocar.
- **R6.** Uma chamada não atendida deve virar uma linha na conversa da
  pessoa (ou do grupo): "Chamada de voz perdida" ou "Chamada de vídeo
  perdida", com a hora, e conta como não lida; atendida ou recusada em outro
  aparelho vira "Chamada de voz atendida em outro aparelho" ou "recusada em
  outro aparelho"; recusada aqui, "Chamada de voz recusada". Perdida com a
  conversa aberta e à vista não conta como não lida. Chamada que
  chegou enquanto o leitor estava desconectado vira só a linha de perdida
  (e o aviso de perdida, se recente), sem aviso de "está ligando". A mesma
  chamada nunca vira duas linhas.
- **R7.** Se a conversa de quem liga estiver trancada (spec 52, R28), o
  aviso deve dizer só "Chamada numa conversa trancada" (ou "Chamada perdida
  numa conversa trancada"), e a faixa só deve mostrar o nome com
  "Trancadas" aberta.
- **R8.** Chamada de vídeo e em grupo, e as janelas avulsas do leitor,
  continuam abrindo o site para ligar (spec 52, R25).

### Etapa 2 — chamada de voz no leitor (ideia B)

- **R9.** **Atender** (só voz, individual) deve atender pelo próprio
  leitor: a janela principal pede o microfone ao sistema, com cancelamento
  de eco, redução de ruído e ganho automático, e uma barra no topo mostra
  quem é, "Conectando…" e, com som, o tempo da chamada. Chamada de vídeo ou
  em grupo não tem **Atender** (só pelo site, R4).
- **R10.** No cabeçalho de uma conversa individual, **Ligar (voz)** deve
  ligar pelo leitor ("Chamando…", "Tocando…", depois o tempo); o botão de
  vídeo ao lado abre o site. Conversa de grupo mantém o botão que abre o
  site.
- **R11.** Deve haver no máximo uma chamada em curso no Papeo: com uma em
  curso, as outras que tocarem não têm **Atender** (só pelo site e
  **Recusar**), e ligar avisa "Já há uma chamada em andamento.".
- **R12.** **Silenciar o microfone** deve mandar silêncio no lugar do som
  (o microfone não sai da janela) e avisar a biblioteca (ainda conectando,
  assim que a chamada chegar); o botão mostra o estado e volta atrás se a
  biblioteca recusar.
- **R13.** **Desligar** deve encerrar a chamada e fechar o microfone. Ao
  terminar (por qualquer lado), a conversa ganha a linha "Chamada de voz
  feita" ou "recebida" com a duração, "Chamada de voz sem resposta" (feita
  sem atender) ou "perdida".
- **R14.** Com o app bloqueado, as chamadas que tocam não aparecem e
  atender ou ligar é recusado; a chamada já em curso continua, e a barra
  mostra só "Chamada do WhatsApp", o estado e **Desligar** (sem nome nem
  conversa).
- **R15.** Só a janela principal deve levar o som da chamada: os comandos
  de atender, ligar e microfone recusam outra janela, e os sites (`svc-*`)
  não têm nenhum dos comandos.
- **R16.** Problemas na chamada devem aparecer na barra por 8 s: sem
  conexão com o servidor de chamadas, som que chega mas não toca, som que
  parou de chegar, som que não montou; os que impedem a chamada a
  encerram.
- **R17.** (alterado) Sem acesso ao microfone (recusado, sem aparelho ou
  que não abriu), o Papeo deve avisar "Sem acesso ao microfone", com o que
  o sistema informou: liberar o Papeo nos ajustes de privacidade, nenhum
  microfone encontrado, ou o nome do erro nos outros casos. A chamada
  continua tocando (dá para atender pelo site ou recusar).
- **R18.** A chamada deve acabar quando a conta sair do leitor, for
  desvinculada, a sessão parar ou o app fechar, e quando a janela principal
  deixar de receber o som.
- **R19.** (novo) Enquanto a faixa de chamada estiver à vista (tocando ou
  em curso), os avisos da janela devem aparecer na própria faixa, no lugar
  da linha de estado, com a ação do aviso quando houver. Vale para a falha
  ao atender, recusar, silenciar e desligar, que fica 8 s. A faixa ocupa o
  lugar dos avisos e não pode escondê-los. Com o app bloqueado, a faixa não
  mostra avisos. (Relato do Ygor, 2026-12-10, no Mac: **Atender** não
  atendia e "nada mudava"; o aviso da falha saía atrás da faixa.)

## Biblioteca

A biblioteca (whatsapp-rust 0.8) tem chamadas de voz e vídeo, individuais e
em grupo, atrás de recursos opcionais: `voip-mlow` (codec MLOW, Rust puro),
`voip-libopus` (Opus, exige compilar a libopus em C) e `voip-relay-native`
(UDP com DTLS/SCTP até os servidores de mídia do WhatsApp). O app liga
`voip-mlow` e `voip-relay-native`. O áudio entra e sai em blocos de 960
amostras (60 ms), 16 kHz, mono, `i16`, por canais (`AudioSource`,
`AudioSink`); a biblioteca cuida do atraso da rede (jitter buffer) e das
perdas (concealment), mas não cancela eco nem reduz ruído. Sem Opus, o
começo da chamada que o app oficial manda em Opus (`ForeignAudio`) não toca.
A própria biblioteca diz que Windows e macOS não são testados por ela; os
testes dela rodaram no Windows (ver Verificação).

O exemplo `chamar` (recurso `chamadas` do `papeo-whatsapp`, só para teste)
liga e atende com voz pelo microfone e alto-falante padrão (crate `cpal`) e
mostra os eventos de chamada:

```text
cargo run -p papeo-whatsapp --example chamar --features chamadas --release -- <pasta> ouvir
cargo run -p papeo-whatsapp --example chamar --features chamadas --release -- <pasta> atender
cargo run -p papeo-whatsapp --example chamar --features chamadas --release -- <pasta> ligar 5511987654321
```

A pasta vincula um aparelho novo (QR ou `--telefone`); usar fone de ouvido;
ao terminar, desvincular no celular e apagar a pasta.

## Perguntas

- [ ] P1. O leitor recebe a chamada (`chamar … ouvir` ou o app mostram a
  faixa ao ligarem para a conta)? A presença manual do leitor (nunca
  "disponível") não impede? (Ygor, com conta real.)
- [ ] P2. O site, aberto depois de a chamada começar a tocar, ainda toca a
  tempo de atender? (Ygor, com o site vinculado.) Se não tocar, **Atender
  pelo site** vira "Atender pelo celular" (só fecha a faixa).
- [ ] P3. Atender e ligar pelo leitor conectam e o som fica bom no Windows
  (e no Mac)? O app oficial aceita o MLOW (sem Opus), ou a barra mostra "O
  som da outra pessoa chega, mas o leitor não consegue tocar"? Quanto tempo
  até o som? (Ygor; decide se precisa da libopus.)
- [ ] P4. Toque contínuo enquanto a chamada toca, ou o som do aviso uma vez
  basta? (Ygor.)
- [ ] P5. O cancelamento de eco do WebView2 e do WKWebView cobre o som
  tocado pelo Web Audio (alto-falante sem fone)? Se não, o som da outra
  pessoa volta para ela; a saída seria tocar por um `<audio>` com
  `MediaStream` ou recomendar fone. (Ygor, chamada sem fone.)

## Design

- **Módulos:**
  - `crates/papeo-whatsapp/src/session/call.rs`: `on_call` intercepta
    `Event::IncomingCall` (oferta e aviso de oferta), `MissedCall` e
    `CallEndedElsewhere` antes do `translate` e emite `WaEvent::CallRing`
    (`CallOffer`: código, conversa, LID, vídeo, grupo, da fila, hora) e
    `WaEvent::CallGone { offer, outcome }`. O `CallBook` (`Mutex` da sessão)
    guarda as que tocam (no máximo 8, 60 s; a da fila não toca) e a chamada
    em curso com o `CallHandle`; as que param de tocar (prazo, fila) ficam
    lembradas por 10 min (até 32) para a linha sair com o tipo e a conversa
    certos quando o aviso de perdida chegar, sem aviso em dobro; o aviso de
    oferta sem mídia (`OfferNotice`) não tem **Atender**; atender ou recusar
    que falha devolve a oferta às lembradas.
    `Session::call_accept`, `call_start`,
    `call_reject`, `call_end`, `call_mute`; `follow` acompanha a chamada
    (fim, eventos de mídia e, a cada 500 ms, a fase) e emite
    `WaEvent::CallState { id, state }` até `Ended { talked, problem }`.
  - `src-tauri/src/whatsapp/calls.rs`: `CallSlot` (a chamada em curso no
    app: conta, código, conversa, quem ligou, canal do microfone, início,
    tempo com som, mudo, estado), `on_ring` (aviso pelo `notify::deliver`,
    abre `wa:<jid>`), `on_gone` e `on_state` (linha na conversa pelo
    `Store::add_call`), `drop_call_of` (sessão parou) e os comandos. O som
    vai pelo `tauri::ipc::Channel` (bytes crus) e volta pelo `wa_call_mic`
    (corpo cru). Evento `papeo://wa-call` (`{ id }`, com `state` quando a
    chamada em curso muda) só para a janela principal; a tela pede
    `wa_calls`.
  - Tela: `src/lib/whatsapp/CallBar.svelte` (faixa e barra, em
    `App.svelte`, por cima de tudo, também do bloqueio), `calls.svelte.ts`
    (estado e ações), `callAudio.ts` (`getUserMedia` com
    `echoCancellation`, `noiseSuppression`, `autoGainControl`; um
    `AudioContext` interativo) e `callWorklet.js` (`papeo-mic`: mistura os
    canais e desce para 16 kHz pela média de cada janela, repetindo a
    amostra quando a placa é mais lenta, como o fone Bluetooth no viva-voz
    a 8 kHz; blocos de 960; `papeo-speaker`: sobe para a taxa da placa por
    interpolação linear, no máximo 400 ms na fila). `WhatsAppReader.svelte`
    (botões do cabeçalho e linhas de chamada), `format.ts` (`callLabel`,
    prévia "📞 …"), `api.ts`, `whatsapp/mock.ts` (`?chamada` ou
    `?chamada=video` faz a Ana ligar 2 s depois de a conta conectar;
    `?chamada=duas`, também o Marcos; `?chamada=viva` abre com uma chamada
    em curso sem som, como depois de recarregar).
  - Faixa e barra numa linha só, dentro da barra do app (até y = 56):
    abaixo dela fica a webview nativa do site, por cima da interface (R2).
    À vista fica a chamada em curso ou, sem ela, a mais antiga que toca
    (uma nova não troca os botões sob o ponteiro; `wa_calls` lista da mais
    nova para a mais antiga e, no mesmo segundo, a que chegou depois
    primeiro); as outras ficam num
    botão "+N" (`aria-expanded`) cuja lista, aberta, chama
    `set_overlay(true)` como os modais e fecha com Esc (o foco volta ao
    "+N"; com um site na tela, `set_overlay(false)` devolve o teclado ao
    site, como depois de um modal), com um clique fora ou com **Atender
    pelo site**. Se o botão com o foco some (atendida, recusada, outra na
    frente), o foco fica na faixa. As escondidas são anunciadas ao chegar
    por uma região `alert` só para o leitor de tela, sem reler as outras
    (a que passa a ser a principal é anunciada de novo, com os botões).
    Com problema na chamada, a linha do problema toma o lugar do estado.
    Estreita (até 600 px), os botões ficam só com o ícone, com o nome para
    o leitor de tela. Atender, Recusar e Desligar têm cores fixas (branco
    acima de 4,5:1 nos três temas). Bloquear e desbloquear releem `wa_calls`:
    a que tocou com o app bloqueado aparece ao desbloquear (R14).
- **Dados persistidos:** a linha da chamada é uma mensagem local em
  `chats.json` com id `call:<código>`, `kind: other` e o campo novo `call`
  (`{ video, group, outcome, secs }`, `serde(default)`, fora quando vazio);
  a prévia da conversa também leva `call`. Uma versão antiga lê a linha
  como mensagem que o leitor não mostra, em vez de falhar no tipo novo.
  `Kind::Other` ganha `#[serde(other)]` para tipos futuros. Nada entra no
  backup nem na sincronização (como o resto da spec 52). Nenhum som é
  gravado.
- **Comandos e permissões:** `wa_calls`, `wa_call_accept(id, call,
  speaker)`, `wa_call_start(id, chat, speaker)`, `wa_call_reject(id,
  call)`, `wa_call_end`, `wa_call_mute(muted)` e `wa_call_mic` (corpo cru:
  1 a 8 blocos de 1920 bytes), só na capability `default`, nunca em
  `services`. Atender pelo site usa `mail_show_site`. `build.rs`,
  capability, `permissions/autogenerated`, `api.ts`, `whatsapp/mock.ts` e
  `arquitetura.md` atualizados.
- **Concorrência:** os eventos chegam na tarefa da sessão; `CallSlot` tem
  `Mutex` próprio, pego sozinho (nunca com o registro, um guarda da loja ou
  o `AppState`); `CallBook` só dentro da sessão; nenhum guarda atravessa
  `.await`. Atender e ligar reservam a vaga antes de chamar a biblioteca
  (com prazo de 30 s) e soltam se falhar ou o pedido cair (a guarda
  `Claim` da sessão solta a vaga dela); no prazo, a sessão marca a chamada
  para encerrar e o app espera mais 5 s para a biblioteca entregá-la e ela
  acabar. Ligar usa um código provisório (`start:<número>`, sem o endereço da
  conversa) até a biblioteca
  dar o real; um fim atrasado de outra chamada não o consome. **Desligar**
  ou mudo enquanto a biblioteca ainda monta a chamada valem assim que ela
  chegar. A vaga do app sai em toda parada da sessão da conta (sair do
  leitor, trocar de sessão, desvincular, remover a conta, "Esqueci o
  PIN"), porque o fim
  vindo da sessão velha não chega mais. Cada par de canais de som tem um
  número: um canal velho não toca nem encerra a chamada nova. O microfone vai por uma fila
  de 4 blocos que descarta o mais velho (o atraso nunca cresce); o som da
  outra pessoa, por uma fila de 16; se a janela não recebe, a chamada acaba.
  O `Channel` manda por `eval`, que não falha numa página recarregada: por
  isso a tela, ao carregar, encerra a chamada em curso que não tem som
  aberto nela (o som ficou na página anterior; R18).
- **Segurança e privacidade:** nenhum site remoto chama os comandos novos;
  atender, ligar e o microfone exigem a janela principal (`UI_WEBVIEW`);
  atender e ligar exigem o app desbloqueado e a conta no leitor, e ligar,
  a conversa destrancada. O microfone só abre depois de **Atender** ou
  **Ligar** e fecha ao fim da chamada (o indicador de microfone do sistema
  aparece). Mudo manda zeros pelo worklet. O aviso e a faixa de conversa
  trancada não levam nome nem o endereço da conversa (R7); bloqueado, a
  tela não recebe nome nem conversa (R14). As linhas de chamada nunca vão
  ao WhatsApp: `Store::find` (citar, reagir, encaminhar, apagar) não as
  acha e o "lido" pula essas linhas. Nada de som ou de endereço vai para
  os logs. O microfone abre antes de o backend conferir o pedido (a
  chamada pode já ter parado de tocar); nesse caso ele fecha na hora, com
  o aviso do erro.
- **Plataformas:** a janela principal pede o microfone como as mensagens de
  voz do leitor (spec 52): o WebView2 mostra o pedido dele na primeira vez;
  o WKWebView libera e o macOS pede pela `NSMicrophoneUsageDescription` do
  `Info.plist`. A dependência nova (`rtc-dtls`, `rtc-sctp` com `ring`) não
  precisa de C além do que o app já compila.

## Tarefas

1. [x] Teste `chamar` (ideia B e P1): recurso `chamadas`, exemplo, clippy
   Windows e macOS cruzado.
2. [x] Testes da biblioteca no Windows (voip do `wacore` e do
   `whatsapp-rust`).
3. [x] Etapa 1 (R1–R8) e etapa 2 (R9–R18): sessão, backend, tela, mock,
   testes.
4. [ ] Respostas de P1–P5 com conta real (Ygor). Primeira tentativa no Mac
   (2026-12-10, 0.29.0): a faixa aparece (P1), **Atender** falha por um
   motivo ainda não visto, porque o aviso saía atrás da faixa (R19).
5. [ ] macOS de verdade (microfone, som, WKWebView).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R7 | `calls.rs::notify_call` (regras do `notify::deliver`, conversa silenciada, site aberto, trancada sem nome) e `calls()` sem nome nem conversa trancada escondida | clippy cruzado | não verificado (conta real) |
| R2, R3, R4 | mock (`?chamada`, Chromium sem janela, `work/visual/wa-calls/`): faixa com nome, tipo e conta, botões Atender, Pelo site, Recusar; some ao atender e ao recusar; teste `session::call::tests` (toca uma vez, livro com teto e prazo, perdida e outro aparelho tiram) | clippy cruzado | não verificado (conta real) |
| R5, R6 | mock: recusar vira "Chamada de voz recusada"; testes `missed_and_elsewhere_stop_the_ring`, `expired_and_queued_offers_keep_their_kind`, `store::tests::call_lines_count_once_and_old_readers_cope` (ordem, uma por chamada, não lida, leitor antigo, fora do "lido") e `an_old_call_line_on_a_full_chat_is_left_out` | clippy cruzado | não verificado (conta real) |
| R8, R10 | mock: "Ligar (voz)" e vídeo pelo site na conversa individual; grupo sem ligar pelo leitor; ligar mostra "Chamando…", "Tocando…" e o relógio; linha "Chamada de voz feita" | clippy cruzado | não verificado (conta real) |
| R9, R12, R13 | mock com microfone falso: atender pelo teclado (Enter), "Conectando…", relógio, blocos do microfone chegando ao backend, mudo (`aria-pressed`) e de volta, desligar fecha o microfone (sem blocos novos) e grava "Chamada de voz recebida · 0:02"; `tests/call-worklet.test.mjs` (48, 44,1 e 8 kHz, blocos de 960, mudo, corte, fila de 400 ms, interpolação) | clippy cruzado; WKWebView não verificado | não verificado (conta real) |
| R11 | mock: segunda ligação com uma em curso avisa "Já há uma chamada em andamento."; `claim` do app e da sessão; teste `a_dropped_claim_frees_the_slot` | clippy cruzado | ok (mock e teste) |
| R14, R15 | `ensure_reader` recusa bloqueado; `ensure_main` em atender, ligar e microfone; só a capability `default`; `calls()` bloqueado sem nome nem conversa (mock igual; não exercitado no navegador) | clippy cruzado | não verificado (app) |
| R16, R17 | `follow` (problemas de mídia, os terminais encerram); mock sem permissão de microfone: aviso "Sem acesso ao microfone." e a chamada continua tocando | clippy cruzado | ok (mock) |
| R17 (motivo), R19 | mock no navegador (`call-notice.cjs`, Chromium sem permissão de microfone): antes da correção o aviso ficava inteiro atrás da faixa (`elementFromPoint` em três pontos); depois, "Sem acesso ao microfone. Libere o Papeo nos ajustes de privacidade." aparece na faixa da chamada que toca, some sozinho e a chamada continua tocando; aviso de outra tela e aviso com ação aparecem na faixa da chamada em curso; sem faixa, o aviso de sempre; claro e escuro, 1280 e 960 px, inglês. Sem teste: os outros motivos do microfone (sem aparelho, erro com nome) | não verificado | não verificado (app) |
| R18 | `drop_call_of` em `sync`, `start_session`, `stop_all`, `stop_quiet`, `unlink` e `forget_remote`; a chamada acaba na biblioteca antes de parar ou desvincular; `plumb` encerra a chamada dos seus canais se a janela não recebe | clippy cruzado | não verificado (app) |
| R2, R14 (faixa) | mock (`?chamada`, `?chamada=duas`, Chromium sem janela, pt e en, 1280, 601, 600 e 390 px): faixa e barra numa linha de 44 px que termina em y = 50, sem estouro; matriz nos temas claro, escuro e OLED em 1280 e 390 px (tocando, vídeo, lista, em chamada com problema, bloqueado): contraste de texto ≥ 4,5:1 e de ícone ≥ 3:1, foco visível; a mais antiga à vista e "+1" anunciado; Enter abre a lista com `set_overlay(true)`, Tab entra nela, Esc fecha e devolve o foco, clique fora fecha; recusar na lista e atender com outra tocando mantêm o foco na faixa; **Atender pelo site** na lista fecha a lista; problema na mesma linha; chamada que toca com o app bloqueado aparece ao desbloquear | clippy cruzado; WKWebView não verificado | não verificado (app nativo, webview do site por cima) |
| R18 (recarregar) | mock `?chamada=viva`: a tela que carrega com uma chamada em curso sem som a encerra | clippy cruzado | não verificado (app nativo) |
| Revisão | revisão crítica independente: 1 alto (vaga presa ao parar a sessão), 4 médios (recibo de leitura com id de chamada, id de conversa trancada na tela, prazo sem cancelar, perdida com tipo errado) e baixos, corrigidos; segunda revisão sobre as correções: 2 médios (desvincular e remover a conta sem soltar a vaga; oferta perdida quando atender ou recusar falha) e 2 baixos (código provisório com o endereço; recibo de leitura redundante, aceito), corrigidos os três primeiros | — | — |
| Teste `chamar` | `cargo build -p papeo-whatsapp --example chamar --features chamadas` e clippy `-D warnings` (Windows e `aarch64-apple-darwin`) | clippy cruzado | compila; chamada real não verificada |
| Biblioteca | cópias em `work/libtest`: `wacore` `cargo test --lib --features voip-mlow voip` 967 ok (1 ignorado); `whatsapp-rust` `--features voip-mlow,voip-relay-native,bench-harness voip` 339 ok, `handlers::call` 82 ok | — | ok (teste) |
