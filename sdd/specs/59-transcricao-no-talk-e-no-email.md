# 59 — Transcrição de áudio no Talk e em anexos de e-mail

- **Estado:** implementada (pedido do usuário, 2026-12-10; conferência no app nativo pendente)
- **Versão:** 0.29.0
- **Relacionadas:** 58 (transcrição local de áudio: modelos, processo,
  limites), 29 (leitor do Talk: arquivos da mensagem), 09 e 24 (e-mail:
  anexos), 55 (e-mail em outra janela)

## Problema

A spec 58 transcreve só a mensagem de voz do WhatsApp (Opus). O Ygor pediu
(2026-12-10, resposta à pergunta da spec 58) que o Talk e os anexos de
e-mail entrem na etapa seguinte. Neles o áudio chega como arquivo comum:
gravação do celular (M4A), MP3, WAV. Para isso o motor precisa ler esses
formatos.

## Fora do escopo

- Guardar a transcrição: o Talk não guarda mensagens no computador e a
  cópia do e-mail sem rede não muda de formato. O texto vale enquanto a
  conversa ou a mensagem está aberta.
- Buscar pelo texto transcrito no Talk e no e-mail.
- Outros formatos (Ogg Vorbis, FLAC, AMR, WMA) e a trilha de áudio de
  vídeos.
- Tocar o áudio dentro do leitor do Talk ou do e-mail (continua abrindo
  pelo visualizador ou salvando).
- Arquivos do Nextcloud (spec 51) e documentos abertos no Papeo.
- Tudo o que a spec 58 deixou de fora (placa de vídeo, tradução, tempos,
  quem fala).

## Requisitos

- **R1.** Em arquivo de áudio de uma mensagem do leitor do Talk, a pessoa
  deve poder pedir "Transcrever".
- **R2.** Em anexo de áudio de um e-mail, no leitor e na janela da
  mensagem (spec 55), a pessoa deve poder pedir "Transcrever". Sem rede,
  só o anexo guardado (spec 42, R26) pode ser transcrito.
- **R3.** O botão aparece pelo nome ou pelo tipo declarado do arquivo
  (`.mp3`, `.m4a`, `.aac`, `.wav`, `.ogg`, `.oga`, `.opus`, ou tipo
  `audio/…`). O formato de verdade é reconhecido pelo conteúdo: o nome e o
  tipo declarado podem estar errados.
- **R4.** O Papeo deve transcrever MP3, AAC (em M4A/MP4 ou solto), WAV e
  Opus em Ogg, neste computador, com o modelo instalado e as regras da
  spec 58: andamento e "Cancelar" (R4), idioma da interface (R7), até 30
  minutos (R8), processo separado com prazo e teto de memória (R9), um
  áudio por vez no app, contando o WhatsApp.
- **R5.** O texto deve aparecer numa janela sobre o leitor, com o nome do
  arquivo, o aviso de que foi feito no computador e pode ter erros, e
  "Copiar". Enquanto a conversa ou a mensagem estiver aberta, pedir de
  novo o mesmo arquivo mostra o texto já feito, com "Transcrever de novo".
- **R6.** Limites: arquivo de até 64 MB no Talk e no e-mail. Se não houver
  modelo instalado, se o arquivo não for de um formato aceito, ou se
  passar de um limite, então o Papeo deve dizer o motivo, sem tentar.
- **R7.** No leitor do WhatsApp, o áudio que não é Opus (MP3 ou M4A
  encaminhado) passa a ser transcrito também, com o limite de 16 MB de lá
  (altera a spec 58, R4 e R8).
- **R8.** Se o app for bloqueado, a conta sair ou mudar, "Esqueci o PIN"
  acontecer, ou a janela que pediu for fechada enquanto o arquivo é
  baixado ou transcrito, então o Papeo deve encerrar o trabalho e não
  mostrar texto.
- **R9.** "Cancelar" e fechar a janela da transcrição só encerram o pedido
  daquela janela: não atingem a transcrição pedida em outra janela nem a
  do WhatsApp.

## Perguntas

- [ ] O texto não fica guardado (some ao trocar de conversa ou de
  mensagem). Guardar exigiria um arquivo novo por conta, com texto de
  mensagem dentro. Fica assim, ou vale guardar? (Ygor)
- [ ] 64 MB por arquivo: cabe um WAV de 16 kHz com os 30 minutos do
  limite (58 MB), mas não um WAV de estúdio (48 kHz estéreo passa disso
  em 6 minutos). Basta? (Ygor)
- [ ] As gravações de voz do Talk não foram conferidas com um servidor de
  verdade: o formato depende de quem gravou (navegador, Android, iPhone).
  Conferir com uma conta real se alguma chega num formato fora da lista.
  (Ygor)

## Design

- **Motor (`crates/papeo-speech`):**
  - `audio::decode_any(bytes, max_samples)`: Opus em Ogg segue pelo
    caminho da spec 58; o resto passa pelo `symphonia` (Rust puro,
    MPL-2.0; só MP3, AAC, MP4 e WAV ligados), com a mistura para mono a
    cada pacote e a conversão para 16 kHz em fluxo (`resample`, filtro de
    seno cardinal com janela, tabela pronta), para a memória não crescer
    com a taxa do arquivo. Pacote recusado é pulado; maioria recusada é
    arquivo danificado.
  - `looks_like_audio(bytes)`: o começo do arquivo (Ogg, RIFF/WAVE, ID3 ou
    quadro MPEG, ADTS, `ftyp`), para o app recusar sem abrir o processo.
  - `Error::NotOpus` vira `Error::Unsupported` (código `unsupported`).
  - `MAX_BYTES` sobe para 64 MB (o quadro de entrada do processo); o
    WhatsApp guarda o limite dele (16 MB).
- **App:**
  - `speech.rs`: `transcribe` deixa de exigir Ogg (usa
    `looks_like_audio`); `transcribe_for(app, pedido, buscar, parar)`
    junta o que o Talk e o e-mail têm em comum: toma a vez antes de
    buscar o arquivo, avisa o andamento e o fim à janela que pediu
    (`papeo://transcribe`), e confere o cancelar, as guardas e se a
    janela ainda existe durante a busca, enquanto o processo roda e antes
    de devolver o texto.
  - Cada pedido tem dono: a janela que chamou e o número que ela deu ao
    pedido (`Ticket`). `cancel_for` só marca a vez desse par; se o
    cancelar chegar antes de a vez começar, fica guardado (até 16) e a vez
    é recusada quando chegar. `cancel` (o do WhatsApp) só atinge a vez sem
    dono.
  - `talk.rs`: `transcribe` baixa o arquivo pelo WebDAV para a memória
    (até 64 MB), com as guardas de `file` (`still_valid`).
  - `mailbox.rs`: `transcribe` pega o anexo guardado ou do servidor, como
    `preview_attachment`.
- **Comandos e permissões:** `talk_transcribe(id, path, ticket)`,
  `mail_transcribe(id, folder, uid, index, validity, ticket)` e
  `transcribe_cancel(ticket)` em `COMMANDS`, capability `default` (janelas
  `ui`, `rd-*`, `mc-*`, `mv-*`), `api.ts`, mock. O dono do pedido é o
  rótulo da janela que chamou (o backend o lê da chamada, não de um
  argumento) mais o `ticket`. Evento `papeo://transcribe`, emitido para a
  janela que pediu: `{ ticket, done, total }` (zeros enquanto o arquivo é
  buscado) e, no fim, `{ ticket, end: true }`; quem ouve separa o seu
  pelo número (o `listen` comum da tela recebe também o que vai para
  outra janela).
- **Dados persistidos:** nenhum novo. O arquivo baixado para transcrever
  fica só na memória.
- **Concorrência:** a vez de transcrever é a da spec 58 (`speech::begin`),
  nunca junto do `AppState::lock()`; as guardas são conferidas a cada
  250 ms enquanto o arquivo é buscado e enquanto o processo roda. Busca
  interrompida: o download do Talk para; a leitura do anexo no IMAP segue
  até o fim em segundo plano e o resultado é descartado.
- **Segurança e privacidade:** o arquivo é dado externo de qualquer
  remetente: os leitores de MP3, MP4 e WAV rodam só no processo separado
  (prazo, teto de memória, sem rede nem estado do app); o app confere o
  começo do arquivo e o tamanho. Arquivo que declara mais de um milhão de
  pacotes ou mais de 8 canais é recusado. O texto volta pelo filtro da
  spec 58 e é mostrado como texto. Nenhuma conexão nova: o arquivo vem do servidor que
  a conta já usa. O diagnóstico não leva áudio nem texto.
- **Interface:** `TranscriptDialog.svelte` (janela com andamento,
  "Cancelar", texto, aviso, "Copiar" e "Transcrever de novo"); botão no
  arquivo de áudio do `TalkReader.svelte` e no anexo de áudio do
  `MailMessage.svelte`; `isAudioFile(nome, tipo)` em `lib/audioFile.ts`.
- **Plataformas:** igual nas duas. No perfil de versão, os leitores do
  `symphonia` compilam com `opt-level = 3`, como o resto do motor.

## Tarefas

1. [x] Motor: `decode_any`, `resample`, `looks_like_audio` (R3, R4) —
   testes do crate com arquivos de tom em MP3, M4A, AAC e WAV.
2. [x] App: `transcribe_for`, comandos do Talk e do e-mail, cancelar com
   dono, ACL (R1, R2, R6, R8, R9) — testes do app;
   `tests/capabilities.test.mjs`.
3. [x] WhatsApp aceita o que não é Opus (R7).
4. [x] Interface e mock (R1–R5) — `tests/audio-file.test.mjs`; mock no
   navegador.

## Verificação

Feita no Windows (2026-12-10). "Mock" é a interface no navegador com o
backend simulado (45 conferências: Talk e e-mail, claro e escuro,
1280×800 e 960×600, teclado, inglês, sem modelo): confere a tela, não o
backend. "Processo real" é o executável de versão do app como
`--speech-worker`, com o modelo `base` de verdade e a mesma frase de fala
(FLEURS) em MP3, M4A e Opus. O app nativo com uma conta do Talk ou de
e-mail não foi aberto.

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | mock (o arquivo de áudio do Talk tem "Transcrever", o PDF não; janela com andamento e texto). Sem teste: `talk::transcribe` (o download pelo WebDAV e as guardas) | não verificado | não verificado no app |
| R2 | mock (anexo de áudio no leitor e na janela da mensagem; o PDF não). Sem teste: `mailbox::transcribe` (anexo guardado ou do servidor) e o caso sem rede | não verificado | não verificado no app |
| R3 | `tests/audio-file.test.mjs` (nomes, tipo declarado, o que não é áudio); `the_start_of_the_file_tells_what_may_be_audio`; `decodes_mp3_aac_and_wav_by_content` (o formato sai do conteúdo) | não verificado no app | não verificado no app |
| R4 | `decodes_mp3_aac_and_wav_by_content` (tons no lugar em MP3, M4A, AAC solto e WAV de 8, 44,1 e 48 kHz; estéreo vira mono), `resample::tests` (altura, duração e volume de 8 a 96 kHz; o que 16 kHz não carrega sai; o resultado não depende do tamanho dos pedaços; a memória não cresce), `other_formats_are_read_by_content` (o trabalhador); processo real (a frase em MP3 e em M4A transcrita, com andamento e o teto de memória do Job Object; texto equivalente ao do Opus); mock (andamento, "Cancelar") | não verificado | processo real ok; no app, não verificado |
| R5 | mock (nome do arquivo, aviso, "Copiar" leva o texto; pedir de novo mostra na hora com "Transcrever de novo"; trocar de conversa ou de mensagem esquece; cancelar o "de novo" mantém o texto anterior) | não verificado no app | não verificado no app |
| R6 | `other_formats_obey_the_limit_and_survive_a_cut`, `refuses_what_is_not_an_accepted_format`; processo real (PDF e arquivos que só têm o começo de WAV ou de MP3 viram `unsupported`); mock (sem modelo, diz onde baixar). Sem teste: o limite de 64 MB no download do Talk e no anexo | não verificado | processo real ok; no app, não verificado |
| R7 | `tests/wa-labels.test.mjs` (`canTranscribe` aceita MP3 e M4A). Sem teste: `whatsapp::transcribe` com áudio que não é Opus (o caminho é o mesmo da spec 58, não exercitado com conta real) | não verificado | não verificado |
| R8 | Sem teste automático: `transcribe_for` precisa do app (bloqueio, conta que muda e janela fechada durante a busca e o processo) | não verificado | não verificado |
| R9 | `a_cancel_only_reaches_its_own_request` (o cancelar de uma janela não atinge a vez do WhatsApp, de outra janela nem de outro pedido; o que chega antes da vez fica guardado e vale uma vez; o guardado tem limite); mock (cancelar e fechar) | não verificado no app | não verificado no app |

Tempos do processo real (Intel i9-9900KF, executável de versão, modelo
`base`, contando abrir o processo e o modelo): 11 s de fala em MP3 em
3,3 s e em M4A em 3,0 s. Decodificar 30 minutos (29 MB, 44,1 kHz estéreo)
antes de abrir o modelo levou 9,4 s em MP3 e 8,3 s em M4A, contra os 2
minutos do prazo inicial (não medido em máquina fraca). O executável foi
de 37,33 MB (spec 58) para 38,06 MB com os leitores novos. Gates:
`work/gates-e7/summary-rodada2.txt` (o clippy acusou um comando com
argumentos demais, corrigido) e `summary-final-rust.txt` (depois dos
últimos acertos, só Rust; o executável de versão medido é anterior a
eles, que não tocam o processo de transcrição).

Revisão independente do diff (2026-12-10): nenhum bloqueante; três
importantes (janela fechada deixava a transcrição sem dono; o bloqueio
não interrompia o download; cancelar sem dono podia atingir outra
transcrição ou se perder) e menores, corrigidos antes da entrega. A
reconferência fechou todos e achou dois menores (a senha do Talk ficava
na memória durante a transcrição; uma frase pendente aqui), corrigidos
sem outra reconferência.
