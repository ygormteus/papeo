# 12 — Memória, hibernação e volta do repouso

- **Estado:** entregue (0.1–0.13), retroativa
- **Relacionadas:** 01, 04, 09

## Problema

Cada WhatsApp Web passa de 1–2 GB com o tempo. Depois de horas em repouso,
sites podem ficar presos carregando.

## Requisitos

- **R1.** O Papeo deve mostrar a memória de cada conta (footprint no macOS,
  árvore de processos do WebView2 no Windows).
- **R2.** O Papeo deve hibernar uma conta parada depois do tempo escolhido
  (até 24 h) ou à mão, nunca com download em curso.
- **R3.** Enquanto hibernada, a conta não recebe notificações (exceto e-mail
  por IMAP).
- **R4.** Onde o limite de memória estiver ligado (padrão 2 GB), o Papeo
  deve recarregar uma conta acima dele fora de vista, parada há 10 min,
  sem mídia e no máximo 1 vez por hora.
- **R5.** Quando o computador voltar do repouso (salto de 5 min ou mais no
  relógio), o Papeo deve esperar a pessoa presente (tela acesa, uso há
  menos de 2 min) e a rede, e então reabrir as contas carregadas, a visível
  primeiro e as demais a cada 3 s.
- **R6.** O botão Recarregar e ⌘R devem fechar e recriar a webview (com
  download em curso, só recarregar).
- **R7.** O relatório de memória no Windows deve montar o mapa de processos filhos uma vez por relatório.
- **R8.** Um site não deve manter a saída de áudio aberta em silêncio. No
  WebKit, um `AudioContext` rodando segura o alto-falante mesmo sem som:
  o `coreaudiod` gasta ~15% de CPU e o Mac não entra em repouso ocioso
  (medido em 28/11/2026, com o Papeo segurando a saída sem tocar nada).
  Sem som em andamento por 5 s, o Papeo deve suspender o contexto e
  religá-lo no próximo som. Com a página fora de vista (conta oculta), deve
  suspender na hora: o WebKit congela os temporizadores de webviews
  ocultas, e a contagem de 5 s nunca terminaria (visto na 0.18.3). Causa
  medida: o WhatsApp Web cria, ao carregar, um `AudioContext` de teste
  (polyfill de Web Audio) que nunca fecha; com o autoplay liberado do
  Tauri, ele roda e segura o alto-falante. O som em andamento inclui fonte tocando,
  elemento de mídia tocando, microfone/fluxo vivo e processamento próprio
  (AudioWorklet, ScriptProcessor: chamadas e a limpeza de voz).
  Contexto que o próprio site suspendeu fica como está.

## Design

`memory.rs`, `idle.rs`, `webviews::{hibernate, restart, reload}`,
`spawn_maintenance` (`lib.rs`), `HomeStats.svelte`,
`homeState.svelte.ts`. R8: `notification_shim.js` observa os
construtores `AudioContext` e dos nós de mídia/AudioWorklet por `Proxy`
(protótipo e `instanceof` do navegador), embrulha o `start` de cada fonte
(o `AudioBufferSourceNode` tem o seu) e os `createMedia*` do
`AudioContext.prototype` (o `OfflineAudioContext` fica de fora). A
limpeza de voz marca o seu contexto com `__papeoAudioKeep` ao criá-lo.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | medição real (~1,1–2,4 GB por WhatsApp) | ok | não verificado |
| R4 | — | não verificado (disparo real) | não verificado |
| R5 | teste `detects_sleep_by_wall_clock_gap`; logs de um repouso real | parcial | não verificado |
| R7 | `memory::children_of` | — | não verificado (só CI) |
| R8 | `tests/notification-shim.test.mjs` (suspende parado; religa no som, inclusive `AudioBufferSourceNode` e durante a suspensão; oculta, suspende na hora; não toca em microfone/worklet, na limpeza de voz nem no que o site suspendeu) | harness WKWebView com o WhatsApp Web (deslogado), visível e oculto: sem audio-out após a suspensão; app logado pendente | não verificado |
