# 58 — Transcrição local de áudio (leitor do WhatsApp)

- **Estado:** implementada (pedido do usuário, 2026-12-09; conferência no app nativo pendente)
- **Versão:** 0.29.0
- **Relacionadas:** 36 (leitor de PDF: processo separado), 52 (WhatsApp
  pelo leitor: R19 mídia, R28 trancadas, R46 busca), 57 (etiquetas em
  mensagens)

## Problema

Pedido do Ygor (2026-12-09): "podemos colocar alguma opção de transcrever
os áudios localmente? […] assim ajudando ser tudo local". Hoje o áudio do
WhatsApp só toca: não dá para ler nem achar pelo assunto ("o áudio sobre
ISS").

## Teste feito antes (2026-12-09)

Whisper em Rust puro (`candle` 0.11.1), só processador, num Intel i9-9900KF
(8 núcleos), com 12 frases reais em português do Brasil que têm
transcrição de referência (conjunto público FLEURS) e um áudio de 81 s
montado com sete delas. Medidor e resultados em `work/transcricao-teste/`
(fora do Git).

| Modelo | Download | Tempo ÷ duração do áudio | Memória | Palavras erradas (frases) | Áudio de 81 s |
|---|---|---|---|---|---|
| tiny | 147 MB | 0,15 | 0,33 GB | 24% | — |
| base | 280 MB | 0,27 | 0,57 GB | 12% | 19 s, 15% |
| small | 925 MB | 0,82 | 1,86 GB | 7% | 58 s, 8% |

- Janelas fixas de 30 s perdem frases inteiras na emenda (26% de erro no
  `small` no áudio de 81 s); cortando no trecho mais quieto dos últimos
  10 s de cada janela, o erro cai para o da tabela.
- Nenhuma dependência precisa de compilador C (o motor em C++,
  `whisper.cpp`, exigiria `cmake` e `clang` em toda máquina de build e no
  clippy cruzado do macOS; por isso ficou de fora).
- O áudio de voz do WhatsApp (Opus) decodifica com `opus-decoder` (Rust
  seguro): igual ao libopus de referência no modo de voz (SILK) e a 31 dB
  dele nos modos híbrido e CELT; a frase codificada como voz do WhatsApp
  foi transcrita igual à original.
- Não medido: máquina mais fraca (limitar as threads não mudou o tempo),
  fala coloquial com ruído (deve errar mais que frase lida), macOS, placa
  de vídeo.

## Fora do escopo

- Placa de vídeo (segunda etapa, depois de medir em máquinas reais).
- Áudio que não seja Opus em Ogg (MP3 e M4A encaminhados), vídeo, o leitor
  do Talk, anexos de e-mail e sites abertos como página.
- Transcrever sozinho o que chega (sempre com o clique da pessoa).
- Traduzir; marcar o tempo de cada trecho; separar quem fala.
- Modelos menores que o `base` (erram demais) e maiores que o `small`.
- Levar o modelo ou as transcrições para o backup e a sincronização.

## Requisitos

- **R1.** As Configurações devem ter "Transcrição de áudio", com os dois
  modelos (`base`, mais rápido; `small`, erra menos), o tamanho do
  download e quanto de memória cada um usa. Nada é baixado sem o clique da
  pessoa.
- **R2.** Quando a pessoa pedir um modelo, o Papeo deve baixá-lo mostrando
  o progresso, com "Cancelar", conferir o tamanho e o SHA-256 de cada
  arquivo e só então dá-lo por instalado. Download que falha ou é
  cancelado não deixa modelo pela metade em uso: cancelar descarta o que
  já veio; o que parou por falha de rede pode continuar de onde parou ou
  ser descartado. Só um modelo fica instalado: instalar o outro tira o
  anterior depois de dar certo.
- **R3.** A pessoa deve poder apagar o modelo instalado; as transcrições
  já feitas ficam.
- **R4.** (alterado pela spec 59, R7: o áudio em MP3, AAC e WAV também
  é aceito) Em mensagem de voz ou áudio do leitor do WhatsApp, a
  pessoa deve poder pedir "Transcrever" (sob o áudio e no menu da
  mensagem). O Papeo transcreve neste computador, sem enviar o áudio a
  lugar nenhum, mostra o andamento e deixa cancelar. Um áudio por vez no
  app. Bloquear o app encerra a transcrição em andamento.
- **R5.** A transcrição deve aparecer junto do áudio, com a indicação de
  que foi feita no computador e pode ter erros, e ficar guardada com a
  mensagem: não é refeita ao reabrir a conversa. A pessoa pode pedir de
  novo (outro modelo) e a nova substitui a anterior.
- **R6.** A busca na conversa (spec 52, R46) deve achar o que está na
  transcrição. Na mensagem etiquetada (spec 57), a transcrição entra na
  cópia da etiqueta, aparece na lista "Etiquetas" e é achada pela busca
  dela; áudio etiquetado que já saiu da conversa é transcrito pela cópia.
- **R7.** O idioma da transcrição é o da interface (português ou inglês).
- **R8.** Limites: áudio de até 16 MB e 30 minutos; texto de até 20.000
  caracteres. Se não houver modelo instalado, se o áudio não for de um
  formato aceito (Opus; MP3, AAC e WAV desde a spec 59), ou se passar do
  limite, então o Papeo deve dizer o motivo, sem tentar.
- **R9.** Se a transcrição falhar, travar ou passar do tempo (10 vezes a
  duração do áudio, mínimo de 2 minutos) ou da memória, então o Papeo deve
  encerrar o trabalho, dizer que não deu e continuar funcionando: o motor
  roda em outro processo.
- **R10.** Mensagem apagada para todos perde a transcrição; conversa
  trancada e app bloqueado valem como para ouvir o áudio (spec 52, R28).

## Perguntas

- [x] De onde baixar: os repositórios `openai/whisper-base` e
  `openai/whisper-small` em `huggingface.co` (licença Apache-2.0), numa
  revisão fixa e com SHA-256 conferido. O Papeo passa a falar com esse
  servidor quando a pessoa clica em baixar. Aceito assim, sem cópia
  hospedada junto das versões (Ygor, 2026-12-10). Nenhum modelo vem
  escolhido: a pessoa clica em "Baixar" no que quiser, e a transcrição
  usa o que estiver instalado.
- [x] Idioma: o da interface basta (Ygor, 2026-12-10); sem escolha
  própria nem detecção pelo áudio.
- [x] Aceito (Ygor, 2026-12-10): o instalador cresce (motor e dependências) e o build fica mais
  longo. Medido em 2026-12-10: o executável do Windows foi de 34,96 MB
  (0.28.0 publicada) para 37,33 MB (build local com esta spec e as specs
  55 a 57), 2,4 MB a mais (7%); o instalador de 11,4 MB deve crescer na
  mesma proporção (não medido, nem o do macOS). Se um dia pesar, o motor
  pode virar um componente baixado à parte.
- [x] Áudio sem fala pode render texto inventado: 1,2 s de dois tons
  viraram "O que é isso?" no `base` (o Whisper faz isso; o corte por
  "sem fala" do modelo não pegou). Fica o aviso "pode ter erros", sem
  recusar áudio curto nem mostrar a confiança (Ygor, 2026-12-10).
- [x] Talk e anexos de e-mail: ficam para a próxima etapa, em spec
  própria, com o decodificador de MP3 e M4A (Ygor, 2026-12-10).
- [ ] Medir numa máquina comum de escritório antes de publicar: se o
  `base` passar de uma vez a duração do áudio, vale avisar na tela. (Ygor)

## Design

- **Módulos:**
  - `crates/papeo-speech` (novo, sem Tauri e sem rede): `ogg` (leitor
    próprio de páginas e pacotes, `OpusHead`; sem o crate `ogg`), `audio`
    (Opus → mono 16 kHz com `opus-decoder`), `chunks` (cortes no trecho
    mais quieto), `whisper` (modelo pelo `candle`, decodificação gulosa
    com recuo de temperatura, como o exemplo oficial), `models` (catálogo:
    repositório, revisão, arquivos com tamanho e SHA-256, memória e teto).
    Os filtros de mel (`melfilters.bytes`, 64 KB) vêm do exemplo do
    `candle`, que os tirou do Whisper (MIT). No perfil de versão do app
    (`opt-level = "s"`), o crate e o cálculo compilam com `opt-level = 3`.
  - `src-tauri/src/speech_worker.rs`: o processo `papeo --speech-worker`
    (o mesmo executável, sai antes do `Builder`, como o `--pdf-worker`):
    um trabalho por processo, com os quadros do leitor de PDF
    (`pdf_worker::write_frame` e `read_frame`).
  - `src-tauri/src/speech.rs`: pasta dos modelos, download, estado para a
    tela e quem roda o processo: prazo, teto de memória, cancelar.
  - `src-tauri/src/whatsapp.rs`: `transcribe` (áudio pela cópia da
    etiqueta, se houver, ou pelo mesmo caminho de `media`);
    `Store::set_transcript` em `papeo-whatsapp`.
  - Interface: `settings/SpeechSection.svelte` (aba Geral); no
    `WhatsAppReader.svelte`, "Transcrever" sob o áudio e no menu, o
    andamento com "Cancelar", o texto e "Copiar a transcrição"; a lista de
    etiquetas mostra, busca e transcreve pela cópia.
- **Dados persistidos:** `Msg.transcript` (texto numa linha, até 20.000
  caracteres, ausente quando não há) nos arquivos de mensagens do leitor e
  na cópia da etiqueta (`labels.json`, sem mudar a versão: campo
  opcional). Mensagem antiga que o Papeo só tem na memória (spec 54)
  perde a transcrição ao fechar a conversa; etiquetada, fica na cópia.
  Modelos em `<dados>/speech/<modelo>/` (`config.json`, `tokenizer.json`,
  `model.safetensors`, e `ok` com a revisão quando conferidos; só vale a
  pasta com o `ok` da revisão do catálogo); download em
  `<dados>/speech/<modelo>.part/`. Fora do backup e da sincronização; o
  modelo não é dado da pessoa e fica ao bloquear e em "Esqueci o PIN".
- **Comandos e permissões:** `speech_state`, `speech_download(model)`,
  `speech_download_cancel`, `speech_remove`, `wa_transcribe(id, chat,
  msg)` e `wa_transcribe_cancel` em `COMMANDS`, capability `default`,
  `api.ts`, mock. O idioma é o do app (R7), lido no backend. Evento
  `papeo://speech` (estado dos modelos, do download e da vez de
  transcrever, só para a `ui`) e `papeo://wa-transcribe`: o andamento
  (conta, conversa, mensagem, trechos feitos e total; zeros enquanto o
  áudio é buscado) e, no fim, `{ id, end: true }`, qualquer que seja o
  desfecho. A tela mostra o andamento pelo evento, também na outra janela
  da mesma conta, e se libera no fim. De conversa trancada, o andamento só
  sai com "Trancadas" aberta. O texto chega pelo `papeo://wa-message` de
  sempre (na forma de exibição, sem as chaves da mídia) e, na etiqueta,
  pelo `papeo://wa-labels`.
- **Download:** `https:` só, endereço e revisão fixos no catálogo, sem
  prazo total e com 60 s de espera por pedaço; continua por `Range` o que
  já está no disco (refazendo o resumo do que existe) e só aceita a
  continuação que começa onde o arquivo parou; arquivo maior que o
  esperado ou com outro SHA-256 é apagado. "Cancelar" é visto em até
  250 ms mesmo com o servidor mudo, e a cada 1 MB enquanto o que já está
  no disco é reconferido. Antes de gravar a marca, confere de
  novo que os três arquivos estão na pasta com o tamanho do catálogo.
  Confere o espaço em disco antes (sobra de 1 GB, como nos arquivos do
  Nextcloud).
- **Concorrência:** um download e uma transcrição por vez (registro
  próprio, nunca junto do `AppState::lock()` nem do lock do guarda). A vez
  de transcrever (`speech::begin`) é tomada antes de buscar o áudio, no
  mesmo lock que confere o modelo instalado: sem modelo ou com outra
  transcrição, nada é baixado do WhatsApp, e "Cancelar" já vale durante
  essa busca. As limpezas da pasta dos modelos (cancelar, apagar, começar
  ou terminar um download, soltar a vez) acontecem com esse lock e nunca
  tiram o modelo instalado nem o que a transcrição em andamento usa:
  modelo trocado durante uma transcrição só sai quando ela acaba. O
  download parado no meio só sai em "Descartar" ou ao baixar o outro
  modelo. O fim é avisado antes de a vez ser devolvida (o fim de uma
  transcrição nunca chega depois do começo da seguinte). O texto é gravado
  depois, e a transcrição tem guardas próprias, conferidas depois de cada
  espera e a cada 250 ms enquanto o processo roda: `lock::wipes`, a época
  da conta, a conta no leitor com o app desbloqueado e a conversa não
  estar trancada com "Trancadas" fechada. O processo recebe a pasta do
  modelo e os bytes do áudio pela entrada padrão e devolve quadros (`u32
  cabeçalho | u32 carga | JSON | bytes`): `audio` (a duração já
  decodificada: o prazo sai dela; até lá vale o mínimo de 2 minutos, que
  cobre abrir o processo e decodificar: 81 s de áudio levaram 0,07 s, o
  que dá perto de 2 s para os 30 minutos do limite; não medido com áudio
  de 30 minutos nem em máquina fraca), `progress`, e `text` ou `error`.
- **Segurança e privacidade:** o áudio e o texto não saem do computador; a
  única conexão nova é o download do modelo, a pedido, com tamanho e
  SHA-256 conferidos antes do uso (vai o IP e `Papeo/<versão>`). O áudio é
  dado externo: decodificador e motor rodam em outro processo, com teto de
  memória e prazo, sem rede nem acesso ao estado do app; o app só confere
  o começo do arquivo e o tamanho. O texto devolvido é validado (UTF-8,
  sem caracteres de controle nem invisíveis de direção de texto, limite)
  e mostrado como texto. O diagnóstico não leva áudio nem transcrição.
- **Plataformas:** igual nas duas; o teto de memória do processo usa o
  mecanismo do leitor de PDF (Job Object no Windows, vigia no macOS). No
  Windows o processo roda com prioridade abaixo do normal. Fora do
  Windows, se o app morrer no meio, o processo termina sozinho ao fim do
  trecho em curso (não consegue mais avisar o andamento).

## Tarefas

1. [x] Motor (`papeo-speech`): Ogg/Opus, cortes, catálogo (R2, R8) —
   testes do crate.
2. [x] App: modelos, download, processo, comandos e ACL (R1–R4, R8, R9) —
   testes do app (`speech::tests`, `speech_worker::tests`);
   `tests/capabilities.test.mjs` confere só a consistência.
3. [x] WhatsApp: transcrição guardada, busca e etiquetas (R5, R6, R10) —
   testes de `papeo-whatsapp` (`store::labels::tests`).
4. [x] Interface e mock (R1–R7) — `tests/wa-labels.test.mjs`; mock no
   navegador.

## Verificação

Feita no Windows (2026-12-10). "Mock" é a interface no navegador com o
backend simulado (68 conferências, claro e escuro, 1280×800 e 960×600,
teclado e inglês): confere a tela, não o backend. "Processo real" é o
executável de versão do app como `--speech-worker`, com os modelos `base`
e `small` de verdade e áudios Ogg/Opus de fala em português (FLEURS),
fora do `cargo test` comum (`real_worker_transcribes_within_the_limits`,
com `PAPEO_SPEECH_EXE`, `PAPEO_SPEECH_MODEL` e `PAPEO_SPEECH_OGG`). O app
nativo com uma conta do WhatsApp não foi aberto.

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `catalog_is_well_formed`; `tests/settings-index.test.mjs`; mock (dois modelos com tamanho e memória, de onde baixa, nada instalado nem baixando ao abrir) | não verificado no app | não verificado no app |
| R2 | `downloads_and_checks_a_file`, `continues_from_what_is_on_disk` (continua por `Range`; servidor que ignora o pedido recomeça), `refuses_what_is_not_the_catalog_file` (outro SHA-256, maior, menor, parte que não é o começo), `cancel_stops_before_writing_more`, `installed_model_needs_the_mark` (sem a marca ou com a de outra revisão não vale; a mais nova vence; a limpeza preserva o instalado, o modelo em uso e o download parado, que só sai em "Descartar"), `partial_download_counts_what_is_on_disk`, contra um servidor HTTP local; `a_silent_server_does_not_hold_the_cancel` (cancelar com o servidor mudo); o catálogo confere com os arquivos baixados no teste e com `huggingface.co` na revisão fixa (SHA-256 dos `config.json`; `Range` responde 206 depois de um redirecionamento); mock (progresso, cancelar, instalado, troca, parado com "Continuar" e "Descartar"). Sem teste: `fetch_model` inteiro e o download real pelo app | não verificado | não verificado no app |
| R3 | `installed_model_needs_the_mark` (só a limpeza da pasta, que preserva o que está em uso); mock ("Apagar o modelo"). Sem teste: `speech::remove` (a recusa com transcrição em andamento) e a transcrição guardada depois de apagar o modelo no app | não verificado no app | não verificado no app |
| R4 | processo real (texto, andamento por trecho, cancelar antes e durante, com o teto de memória do modelo no Job Object: `base` 81 s de áudio em 20 s, `small` 11 s em 9 s); `speech_worker::tests`; `tests/wa-labels.test.mjs` (`canTranscribe`); mock (botão e menu, andamento, cancelar sem erro, fim pelo evento). Sem teste (precisam do app com uma conta): `whatsapp::transcribe` (as guardas, a vez tomada antes do áudio, o áudio vindo do WhatsApp, a mensagem que volta à tela na forma de exibição), `speech::begin` e o encerramento ao bloquear o app | não verificado | processo real ok; no app, não verificado |
| R5 | `transcript_is_kept_searched_and_copied_to_the_label` (guarda, relê do disco, pedir de novo troca); mock (texto junto do áudio com o aviso, continua ao reabrir a conversa, "Transcrever de novo", "Copiar a transcrição") | não verificado no app | não verificado no app |
| R6 | `transcript_is_kept_searched_and_copied_to_the_label` (busca com o trecho falado, cópia da etiqueta), `transcript_of_audio_only_the_label_still_has` (só a cópia; renomear não perde; etiqueta de texto não recebe); `tests/wa-labels.test.mjs` (busca das etiquetas); mock (busca na conversa, lista de etiquetas, transcrição pela cópia) | não verificado no app | não verificado no app |
| R7 | `lang_comes_from_the_interface_tag`; processo real só em português. Sem teste: áudio em inglês e a leitura do idioma no backend | não verificado | não verificado |
| R8 | `ogg::tests` (o que não é Ogg/Opus), `refuses_audio_over_the_limit`, `clamp_text_keeps_whole_chars`, `refuses_what_is_not_ogg_opus`; processo real (lixo vira `unsupported`, pasta sem modelo vira `model`); mock (sem modelo, diz onde baixar e não transcreve) | não verificado no app | processo real ok; no app, não verificado |
| R9 | `deadline_is_ten_times_the_audio_with_a_floor`, `worker_text_is_treated_as_outside_data` (controle, invisíveis de direção, limite igual ao do guarda), `failures_have_a_phrase_each`; processo real (teto de memória menor que o modelo: o processo é encerrado com `memory` e quem chamou segue). Sem teste: o prazo estourando e o vigia de memória do macOS | não verificado | teto de memória ok; prazo não verificado |
| R10 | `transcript_is_kept_searched_and_copied_to_the_label` (apagada para todos: some da mensagem, da cópia e da busca, e não recebe outra). Sem teste: trancadas e app bloqueado em `whatsapp::transcribe` (guardas próprias, no mesmo molde das de `media`: conferidas antes, depois de buscar o áudio, enquanto o processo roda e antes de gravar o texto) | não verificado | não verificado |

Tempos do processo real (Intel i9-9900KF, executável de versão, contando
abrir o processo e o modelo): `base`, 11 s de áudio em 4,4 s e 81 s em
19 s; `small`, 11 s em 11,0 s. Gates: `work/gates-e6/summary-rodada1.txt`
e, depois das últimas correções (só Rust), `summary-final-rust.txt`.

Revisão independente do diff (2026-12-10): um bloqueante (a mensagem
voltava à tela com as chaves da mídia), dois importantes (a vez era tomada
depois de baixar o áudio) e doze menores, corrigidos antes da entrega. A
reconferência achou um defeito novo (soltar a vez apagava o download
parado no meio) e três menores (novo download varrendo o modelo em uso
depois de uma troca; fim atrasado liberando a tela cedo; cancelar não
visto ao reconferir o que já estava no disco), também corrigidos; essas
últimas correções não passaram por outra reconferência. O que ficou sem
teste automático está dito em cada linha.
