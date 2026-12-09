# 53 — Chamadas do WhatsApp com o leitor

- **Estado:** proposta
- **Versão:** —
- **Relacionadas:** 02 (notificações), 05 (bloqueio e privacidade), 12
  (hibernação), 13 (microfone nas chamadas do site), 17 (silêncio), 52
  (WhatsApp pelo leitor; R25 e R28)

## Problema

Com o WhatsApp pelo leitor (spec 52), uma chamada recebida só toca no
celular: o site, que sabe atender, fica fechado para economizar memória, e
o leitor ignora a chamada. Quem está no computador não fica sabendo que
alguém ligou, nem depois (não há "chamada perdida" na conversa). Para ligar,
o botão já abre o site (spec 52, R25).

## Fora do escopo

- Atender ou ligar pelo próprio leitor, sem o site (ideia B, abaixo): fica
  para depois do teste `chamar` e de uma decisão.
- Chamada de vídeo e em grupo pelo leitor, links de chamada, compartilhar
  tela.
- Histórico completo de chamadas vindo do celular (`CallLogSync`): só as
  chamadas recebidas com o leitor ligado.
- Toque contínuo (ringtone): o aviso toca o som de sempre uma vez.

## Requisitos

### Etapa 1 — aviso de chamada (ideia A)

- **R1.** Quando chegar ao leitor uma chamada tocando agora (individual ou
  em grupo, voz ou vídeo), o Papeo deve avisar "‹Nome› está ligando"
  ("Chamada de voz", "Chamada de vídeo", "em grupo") com as regras de aviso
  de sempre: não perturbe, conta silenciada, modo, prévia escolhida e
  bloqueio do app.
- **R2.** Enquanto a chamada tocar, o leitor da conta deve mostrar uma faixa
  com quem liga, o tipo e os botões **Atender pelo site** e **Recusar**,
  também com a conta silenciada ou no não perturbe (a faixa é só visual).
  Clicar no aviso abre a conta no leitor com a faixa.
- **R3.** A faixa deve sumir quando a chamada parar de tocar: quem ligou
  desistiu, foi atendida ou recusada em outro aparelho, foi recusada aqui,
  ou passou de 60 s.
- **R4.** **Atender pelo site** deve abrir o site da conta por cima do
  leitor (o mesmo da spec 52, R25), com "Voltar ao leitor" na barra, e
  trazer a janela à frente. Se o site ainda não estiver vinculado, ele mostra
  o QR do WhatsApp Web; a faixa avisa uma vez que o site precisa ser
  vinculado (uma vez) para atender pelo Papeo.
- **R5.** **Recusar** deve recusar a chamada no WhatsApp: quem ligou vê
  "recusada" e os outros aparelhos param de tocar.
- **R6.** Uma chamada não atendida deve virar uma linha na conversa da
  pessoa (ou do grupo): "Chamada de voz perdida" ou "Chamada de vídeo
  perdida", com a hora; atendida ou recusada em outro aparelho vira
  "Chamada de voz atendida em outro aparelho" ou "recusada". Chamada que
  chegou enquanto o leitor estava desconectado vira só a linha de perdida,
  sem aviso de "está ligando".
- **R7.** Se a conversa de quem liga estiver trancada (spec 52, R28), o
  aviso deve dizer só "Chamada numa conversa trancada", e a faixa só deve
  mostrar o nome com "Trancadas" aberta.
- **R8.** Ligar continua como está: os botões de chamada abrem o site (spec
  52, R25).

## Ideia B — chamada de voz no leitor (em avaliação)

A biblioteca (whatsapp-rust 0.8) tem chamadas de voz e vídeo, individuais e
em grupo, atrás de recursos opcionais que o app não liga: `voip-mlow` (codec
MLOW, Rust puro), `voip-libopus` (Opus, exige compilar a libopus em C) e
`voip-relay-native` (UDP com DTLS/SCTP até os servidores de mídia do
WhatsApp). O áudio entra e sai em blocos de 960 amostras (60 ms), 16 kHz,
mono, `i16`, por canais (`AudioSource`, `AudioSink`); a biblioteca cuida do
atraso da rede (jitter buffer) e das perdas (concealment), mas não cancela
eco nem reduz ruído. Vídeo pede quadros H.264 prontos. A própria biblioteca
diz que Windows e macOS não são testados por ela.

Para saber se vale virar etapa, o exemplo `chamar` (recurso `chamadas` do
`papeo-whatsapp`, só para teste) liga e atende com voz pelo microfone e
alto-falante padrão (crate `cpal`), e também só mostra os eventos de
chamada (base da etapa 1):

```text
cargo run -p papeo-whatsapp --example chamar --features chamadas --release -- <pasta> ouvir
cargo run -p papeo-whatsapp --example chamar --features chamadas --release -- <pasta> atender
cargo run -p papeo-whatsapp --example chamar --features chamadas --release -- <pasta> ligar 5511987654321
```

A pasta vincula um aparelho novo (QR ou `--telefone`); usar fone de ouvido;
ao terminar, desvincular no celular e apagar a pasta.

## Perguntas

- [ ] P1. O leitor recebe a chamada (`chamar … ouvir` mostra "Chamada de
  voz" ao ligarem para a conta)? A presença manual do leitor (nunca
  "disponível") não impede? (Ygor, com o teste; sem isso não há etapa 1.)
- [ ] P2. O site, aberto depois de a chamada começar a tocar, ainda toca a
  tempo de atender? (Ygor, com o site vinculado: ligar para a conta e abrir
  o site pela faixa.) Se não tocar, a etapa 1 ganha a opção "Manter o site
  pronto para chamadas" (site carregado e escondido, com o custo de memória)
  ou o **Atender** passa a ser só pelo celular.
- [ ] P3. Ideia B: `chamar ligar` e `chamar atender` conectam e o som fica
  bom no Windows (e no Mac)? O app oficial aceita o MLOW (sem Opus), ou a
  mídia mostra `AudioSilent`/`NoDecoderForNegotiatedCodec`? Quanto tempo
  até o áudio conectar? (Ygor, com o teste; decide se a ideia B vira etapa
  e se precisa da libopus.)
- [ ] P4. Toque contínuo enquanto a chamada toca, ou o som do aviso uma vez
  basta? (Ygor.)

## Design

- **Módulos (etapa 1):**
  - `crates/papeo-whatsapp`: `session.rs::translate` passa
    `Event::IncomingCall` (oferta e aviso de oferta), `MissedCall` e
    `CallEndedElsewhere` (e o `terminate`/`reject` de quem ligou) a
    `WaEvent::Call { id, chat, video, group, offline, ts }` e
    `WaEvent::CallEnded { id, outcome }`; `Session::reject_call(id, peer,
    creator)` pela `voip().reject_call` (recurso `voip-control` da
    biblioteca: só sinalização, sem codec nem UDP); o endereço de quem liga
    usa o número quando a oferta traz (`caller_pn`).
  - `src-tauri/src/whatsapp.rs`: `Account.ringing` (chamadas tocando, por
    `id`, com prazo de 60 s), aviso por `notify::deliver` (título "‹Nome›
    está ligando", abre `wa:<jid>`), evento `papeo://wa-call` (só a conta;
    a tela pede a lista), linha da chamada na conversa ao terminar.
  - `src/lib/WhatsAppReader.svelte` + `src/lib/whatsapp/CallBanner.svelte`
    (faixa), `api.ts`, `devMock.ts` (`?chamada` simula uma chamada tocando).
- **Dados persistidos:** a linha da chamada é uma mensagem local em
  `chats.json` com `kind: other` e o campo novo `call` (`{ video, group,
  outcome }`, `serde(default)`, fora quando vazio): uma versão antiga lê a
  linha como mensagem que o leitor não mostra, em vez de falhar no tipo
  novo. `Kind::Other` ganha `#[serde(other)]` para tipos futuros. Nada entra
  no backup nem na sincronização (como o resto da spec 52).
- **Comandos e permissões:** `wa_calls(id)` (chamadas tocando, para a tela
  que abre depois do aviso) e `wa_call_reject(id, call)`, só na capability
  `default` (janela do app), nunca em `services`. Atender usa o comando que
  já abre o site (`mail_show_site`). Atualizar `build.rs`, capability,
  `permissions/autogenerated`, `api.ts`, `devMock.ts` e `arquitetura.md`.
- **Concorrência:** o evento da biblioteca chega na tarefa da sessão;
  `lock_accounts` antes de `lock_store`, sem guarda através de `.await`;
  recusar roda com `LIGHT_TIMEOUT`; o prazo de 60 s é um `sleep` por
  chamada que confere a geração da conta antes de tirar a faixa.
- **Segurança e privacidade:** nenhum site remoto chama os comandos novos;
  o aviso de conversa trancada não leva nome (R7); nada de áudio nem mídia
  de chamada passa pelo leitor na etapa 1. A ideia B abriria o microfone
  pelo processo do app (fora da webview): precisaria de indicação visível de
  microfone aberto e da regra de microfone da spec 05.
- **Plataformas:** iguais na etapa 1. Na ideia B, o `cpal` usa WASAPI no
  Windows e Core Audio no macOS (permissão de microfone do sistema pelo
  `Info.plist`); a biblioteca não é qualificada por ela mesma em nenhum dos
  dois.

## Tarefas

1. [x] Teste `chamar` (ideia B e P1): recurso `chamadas`, exemplo, clippy
   Windows e macOS cruzado.
2. [ ] Respostas de P1, P2 e P3 com conta real (Ygor).
3. [ ] Etapa 1 (R1–R8), depois de aprovada — testes: `translate` das
   ofertas, perdida e outro aparelho; prazo de 60 s; linha lida por versão
   antiga; mock da faixa com teclado e temas.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1–R8 | não verificado (proposta) | — | — |
| Teste `chamar` | `cargo build -p papeo-whatsapp --example chamar --features chamadas` e clippy `-D warnings` (Windows e `aarch64-apple-darwin`) | clippy cruzado | compila; chamada real não verificada |
