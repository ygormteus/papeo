# 12 — Memória, hibernação e volta do repouso

- **Estado:** base entregue (0.1–0.13), R10–R16 implementados localmente, com R16 restrito ao autoteste
- **Relacionadas:** 01, 04, 09

## Problema

Cada WhatsApp Web passa de 1–2 GB com o tempo. Depois de horas em repouso,
sites podem ficar presos carregando.

## Requisitos

- **R1.** O Papeo deve mostrar a memória de cada conta (footprint no macOS,
  árvore de processos do WebView2 no Windows).
- **R2.** O Papeo deve hibernar uma conta parada depois do tempo escolhido
  (até 24 h) ou à mão, nunca com download em curso.
- **R3.** O site hibernado deixa de enviar avisos. Os leitores conectados
  continuam com seus próprios canais, inclusive o IMAP.
- **R4.** Onde o limite de memória estiver ligado (padrão 2 GB), o Papeo
  deve recarregar uma conta acima dele fora de vista, parada há 10 min,
  sem mídia e no máximo 1 vez por hora.
- **R5.** Quando o computador voltar do repouso (salto de 5 min ou mais no
  relógio), o Papeo deve esperar a pessoa presente (tela acesa, uso há
  menos de 2 min) e a rede, e então reabrir as contas carregadas, a visível
  primeiro e as demais a cada 3 s. Contas com mídia, rascunho ou download
  detectado ficam fora da recarga automática.
- **R6.** O botão Recarregar e ⌘R devem fechar e recriar a webview (com
  download em curso, só recarregar).
- **R7.** No Windows, o relatório deve consultar apenas os processos do
  Papeo e dos ambientes WebView2 das contas carregadas. Se o runtime não
  fornecer a lista, deve recorrer à árvore de processos com um único mapa
  de filhos por relatório. Sem sites abertos, basta medir o Papeo.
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

- **R9.** Quando solicitado em um autoteste isolado, o Papeo deve medir
  abertura da interface, CPU em repouso, RAM e duração da consulta de memória
  com 1, 5 e 10 contas locais, sem acessar sessões do usuário.

### Economia de RAM (em andamento)

- **R10.** No Windows, ao ocultar um site, o Papeo deve pedir ao WebView2
  memória reduzida sem suspender scripts. Ao exibir, inclusive em janela
  separada, deve voltar ao nível normal. Um runtime antigo continua funcionando.
- **R11.** O perfil Desempenho deve manter os horários e a abertura atuais
  de instalações existentes. O Equilibrado deve restaurar até cinco sites
  automáticos e hiberná-los após 30 min. Economia deve abri-los sob demanda,
  manter até três carregados e hiberná-los após 15 min.
- **R12.** A conta Sempre ativa deve ficar fora da hibernação automática e
  voltar com o app. Sob demanda só deve abrir por ação da pessoa e dormir
  quando sair de uso. Automática segue o perfil e aceita tempo próprio.
  A interface deve avisar que hibernar interrompe os avisos do site.
- **R13.** Se o limite de contas ou o orçamento global de RAM escolhido for
  excedido, o Papeo deve liberar primeiro os sites elegíveis menos recentes.
  Deve preservar telas e painéis abertos, janelas separadas, rascunhos,
  mídia, chamadas e downloads detectados, mesmo se exceder a meta.
- **R14.** O Papeo deve recomendar os leitores de e-mail, Talk e WhatsApp
  para economizar memória e evitar manter o site ocioso em paralelo com
  um leitor conectado. A vinculação experimental do WhatsApp exige escolha
  explícita. Uma falha de IMAP deve preservar o canal alternativo de avisos,
  exceto com a escolha explícita Sob demanda.
- **R15.** Os leitores devem limitar mídia, fotos, prévias e documentos
  retidos em RAM, sem interromper a reprodução ou impedir a releitura.
- **R16.** O autoteste Windows deve experimentar um ambiente WebView2
  compartilhado com perfis nomeados, usando apenas dados sintéticos de
  mesma origem, provar a separação de sessões e medir processos e RAM.
  A versão distribuída deve manter o isolamento atual até o suporte do
  construtor Tauri a perfis nomeados e a validação do ciclo de vida real.

- **R17.** No Windows, o modo experimental deve isolar as sessões em perfis
  WebView2 nomeados no mesmo ambiente, condicionado a suporte verificado.
  O teste usa a integração do Tauri, dados locais e uma pasta própria.
  Não migrar sessões nem acessar o perfil padrão compartilhado quando a
  API faltar. A remoção de um perfil deve preservar os demais e o relatório
  deve contar cada processo uma única vez, também na compatibilidade.
- **R18.** Em Equilibrado ou Economia, sob pressão de memória sustentada no
  Windows, o Papeo pode hibernar um site automático elegível por vez, do
  mais antigo ao mais recente. Respeitar o tempo de proteção, as exceções
  de R13 e os canais alternativos de aviso. Manter Desempenho inalterado.
- **R19.** A restauração deve dar prioridade às contas fixas e à interação
  direta. Espaçar o restante conforme carga e prontidão, com espera limitada,
  reconferindo a política de cada conta. Priorizar os leitores já configurados
  quando puderem manter os avisos, preservando a escolha do usuário.

## Design

R10–R14 reutilizam o laço de manutenção, a medição fora do lock, os
sinais de atividade do site e os comandos de preferências e hibernação.
O orçamento é aproximado, soma o processo principal e os sites medidos.
Na hibernação e na recarga por RAM de um site ocioso, a thread de
manutenção confere a atividade e retira o rótulo Tauri sob o lock.
A ativação seguinte já encontra o site fechado. A recarga manual e a
retomada após repouso fecham fora do lock para permitir uma transferência
de janela em andamento. Ao hibernar com IMAP ativo, o Papeo lembra na
sessão que os avisos ficaram a cargo do leitor, mesmo se a meta mudar.
Restrições de uso têm prioridade sobre os limites. Escolher um perfil
não apaga tempos personalizados. R15 limita caches voláteis por leitor.
R16 e R17 usam uma pasta temporária e o fluxo do Tauri no autoteste.
O modo experimental exige adesão via `PAPEO_EXPERIMENTAL_PROFILES=1` ao
criar a conta. A sessão recebe `webviewProfile` apenas quando habilitada.
Sem o campo, conserva a pasta original. Os perfis dividem o custo estimado
do mesmo navegador inclusive quando o relatório usa a árvore de processos.
A página começa em branco e só recebe o endereço após confirmação do perfil.
Se a conta não abrir, o app reconcilia a seleção e a área visível. A remoção
permanece na fila enquanto o WebView2 conservar uma pasta ativa ou renomeada.
O teste simula também a falta de suporte e o nome de perfil incorreto.

R18 usa duas leituras de 15 s com pelo menos 90% em uso e menos de 1,5 GiB
disponíveis. Respeita prazos personalizados e três minutos de inatividade,
com intervalo mínimo de um minuto entre intervenções adicionais. R19 espera
de 0,5 a 3 s pelo carregamento HTTP(S) e, no Windows, pela disponibilidade
de CPU e RAM. Um clique não passa por essa espera.

R7 usa os identificadores fornecidos pelo WebView2 na thread principal e
consulta a memória residente fora dela. Mantém o prazo único da spec 15,
o formato do relatório e as regras de recarga. R9 reaproveita o servidor
de loopback e a pasta temporária da feature `selftest`. O modo de medição
é optativo e fica fora do app distribuído. Cada execução cria um diretório
exclusivo e o remove após encerrar as webviews. A CPU é a diferença dos
tempos de processador acumulados durante o intervalo real de observação.

`memory.rs`, `idle.rs`, `webviews::{hibernate, restart, reload}`,
`spawn_maintenance` (`lib.rs`), `HomeStats.svelte`,
`homeState.svelte.ts`. R8: `notification_shim.js` observa os
construtores `AudioContext` e dos nós de mídia/AudioWorklet por `Proxy`
(protótipo e `instanceof` do navegador), embrulha o `start` de cada fonte
(o `AudioBufferSourceNode` tem o seu) e os `createMedia*` do
`AudioContext.prototype` (o `OfflineAudioContext` fica de fora). A
limpeza de voz marca o seu contexto com `__papeoAudioKeep` ao criá-lo.

## Tarefas de desempenho

1. R10–R14 — integrar os controles, testar serialização, prioridades e retomada.
2. R15 — limitar o que os leitores retêm e testar descarte e releitura.
3. R16 — medir e validar perfis sintéticos no Windows.

1. [x] R9 — executar a medição local antes e depois.
2. [x] R7 — conferir o caminho direto, o de compatibilidade e a ausência de contas.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | medição real (~1,1–2,4 GB por WhatsApp) | ok | não verificado |
| R4 | — | não verificado (disparo real) | não verificado |
| R5 | teste `detects_sleep_by_wall_clock_gap`; logs de um repouso real | parcial | não verificado |
| R7 | `memory::webview2::tests` e `--perf` com 1, 5 e 10 sites. Em 2026-12-12, uma cópia de teste também simulou a falta da coleção de processos. | não se aplica | caminho direto e 21/21 relatórios completos pela árvore no WebView2 159 |
| R9 | `cargo run -p papeo --features selftest -- --perf`, instruções em `CONTRIBUTING.md` | ok com 1, 5 e 10 sites locais. Em três rodadas instrumentadas, `memory::report` mediu todos os sites nos 15 pontos. | ok com 1, 5 e 10 sites locais |
| R10 | `--perf` lê Low e Normal, testa JavaScript oculto e a visibilidade da janela principal | não se aplica | ok no WebView2 159, inclusive resposta de página com falha simulada da API de nível de memória. Runtime antigo não executado. |
| R11, R12 | `economy::tests`, formato anterior e orçamento em `settings.rs`, `--perf` com 10, 5 e 3 sites e reabertura | perfis e reabertura ok com páginas locais | Na cópia de teste, duas horas sem adiantar o relógio. Economia hibernou aos 15 min e Equilibrado aos 30 min e 14 s. Com seis perfis nomeados em release, 122 amostras em duas horas. Economia hibernou aos 15 min e Equilibrado aos 30 min e 15 s. Sempre ativa e a conta em uso continuaram abertas nas duas rodadas. Restauração na spec 01, R7. |
| R12 | Demonstração no navegador, temas claro, escuro e OLED. Perfil, meta e política por conta. | não verificado | Ao passar para Sempre ativa, um site adormecido aparece em memória. O leitor permanece sem site, e uma conta já aberta conserva o tempo de inatividade. Em 390 px, os campos cabem com a barra recolhida. |
| R13 | `protected_sites_can_exceed_both_limits`, `rechecks_activity_between_closures`, `limits_start_with_oldest_and_count_memory_only_once`, testes do shim e `--perf` | limite de sites e conta visível em teste local | ok com dados sintéticos, sem chamadas reais |
| R14 | `mail_fallback_only_sleeps_when_reader_can_notify` inclui desativar a meta após hibernar, seleção de leitores em `opening_respects_profile_pins_manual_sleep_and_readers` | não verificado no app | política e recomendações na demonstração, com adesão explícita ao WhatsApp. Sem falha de IMAP real. |
| R15 | `tests/media-cache.test.mjs` cobre descarte, reprodução protegida e respostas atrasadas. Autoteste percorre 140 páginas de um PDF de 500 páginas | PDF longo aprovado no autoteste nativo | ok em teste local |
| R16, R17 | `--profiles-separate` e `--profiles` pelo Tauri. Dez contas da mesma origem, cookies, localStorage e IndexedDB. | não se aplica | Aprovados. Dez processos de navegador contra um. Reabertura, remoção seletiva e resíduos conferidos. Falhas de versão e identidade simuladas sem navegar para o site. Em release, três pares de rodadas passaram. Cookies, localStorage e IndexedDB permaneceram isolados após reiniciar e passar do WebView2 158 para o 159 com o processo anterior encerrado. Sem migração de sessões reais. |
| R18, R19 | `resources::tests`, `economy::tests` e `--perf` em release | Restauração e pressão simulada aprovadas nas 13 rodadas completas. Uma tentativa parou antes desse trecho (spec 32). | Três rodadas passaram. Pressão simulada hibernou só a conta permitida. A restauração de três sites começou pela conta fixa. O relógio do sistema e a RAM física não foram alterados. |
| R8 | `tests/notification-shim.test.mjs` (suspende parado; religa no som, inclusive `AudioBufferSourceNode` e durante a suspensão; oculta, suspende na hora; não toca em microfone/worklet, na limpeza de voz nem no que o site suspendeu) | harness WKWebView com o WhatsApp Web (deslogado), visível e oculto: sem audio-out após a suspensão; app logado pendente | não verificado |
