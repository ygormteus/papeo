# 29 — Leitor do Nextcloud Talk

- **Estado:** implementada; R18–R20 implementados (conferência no app nativo pendente)
- **Versão:** 0.17.0; R18–R20 na 0.29.0; correção do R2 na 0.31.2
- **Relacionadas:** 09 (leitor de e-mail, mesmo padrão), 26 (Nextcloud
  Talk pelo site), 11 (backup)

## Problema

O Talk no Papeo é a página do Nextcloud inteira: barra e menus da nuvem,
pesada para ficar aberta, e só avisa enquanto a página está carregada.
Quem quer só conversar precisa de algo direto, leve e com o visual do
Papeo, como já existe para o e-mail (IMAP).

## Fora do escopo

- Chamadas de voz e vídeo: abrem a página do Talk, sob demanda.
- Criar e administrar conversas (participantes, permissões, enquetes,
  salas de espera), editar e apagar mensagens, ler o histórico de chamadas.
- Copiar a interface ou o código do Talk Desktop (só a referência de como
  ele entra: Login Flow v2 e API OCS).

## Requisitos

### Entrar

- **R1.** Ao adicionar um Nextcloud Talk, a pessoa escolhe abrir pelo site
  ou pelo leitor do Papeo; uma conta já existente pode passar para o
  leitor pelo botão da barra.
- **R2.** "Conectar ao Talk" deve usar o Login Flow v2: o Papeo pede o
  login ao servidor, abre a página de aprovação no navegador e espera (até
  20 min, cancelável) a senha de app. Login, segundo fator e SSO ficam no
  navegador; o Papeo nunca vê a senha da pessoa.
- **R3.** O servidor deve ser `https:`; a página de aprovação e o servidor
  devolvido devem ser do mesmo endereço informado.
- **R4.** A senha de app fica no cofre das senhas de e-mail (arquivo 0600
  no macOS, Gerenciador de Credenciais no Windows), presa ao servidor e ao
  usuário. Remover a conta ou desconectar revoga a senha de app no
  servidor (melhor esforço) e apaga do cofre.

### Conversas e mensagens

- **R5.** O leitor deve listar as conversas (nome, foto, última mensagem,
  não lidas, menções), as com não lidas e favoritas primeiro, depois por
  atividade.
- **R6.** Ao abrir uma conversa, mostrar as últimas 50 mensagens, carregar
  as anteriores ao rolar para cima, e receber as novas por espera longa
  (`lookIntoFuture`) só enquanto a conversa estiver aberta.
- **R7.** Enviar mensagem (Enter envia, Shift+Enter quebra linha),
  responder citando, reagir com emoji (e tirar a reação), e marcar como
  lida até a última vista.
- **R8.** Menções: `@` no editor sugere participantes; mensagens mostram
  menções, arquivos e o ator no lugar dos marcadores (`{mention-user1}`,
  `{file}`). Mensagens de sistema aparecem discretas; as de reação e de
  apagar não aparecem.
- **R9.** Anexos: imagem mostra miniatura; clicar abre na visualização do
  Papeo (spec 21) ou salva em Downloads. Enviar arquivo grava na pasta de
  anexos do Talk da pessoa e compartilha na conversa.
- **R10.** Chamada: o botão abre a conversa no navegador (WebRTC fica com
  o navegador; o Papeo não carrega a página).

### Avisos e contador

- **R11.** Sem a página aberta, o Papeo deve consultar a lista de
  conversas a cada 30 s (60 s com outra conta na tela) e manter o
  contador (soma das não lidas) e avisar mensagens novas de outras
  pessoas, com o nome da conversa; o clique abre a conversa no leitor.
- **R12.** Senha de app recusada (revogada no servidor) deve marcar a conta
  para conectar de novo, sem insistir.
- **R13.** O texto enviado sai do campo no envio; o digitado durante o pedido fica, e um erro devolve o texto. O cursor do recebimento só avança com o que a consulta trouxe (mensagens de outros anteriores ao eco entram na ordem).
- **R14.** Reação que falha volta só a reação daquela mensagem.
- **R15.** Arquivo baixado do Talk vai aos pedaços para um temporário (teto de 200 MB) e só então ao destino. O envio lê o arquivo do disco aos pedaços (sem carregá-lo na memória), com `Content-Length` medido e `If-None-Match: *` (nunca sobrescreve); cada tentativa de nome reabre o arquivo do início. Arquivo que cresce ou encolhe depois de medido interrompe o envio com erro (nada truncado, nada além do limite de 100 MB); o último pedaço só sai depois de conferir o fim do arquivo, então o servidor nunca recebe o corpo completo de um arquivo que cresceu. Download e medida usam disco assíncrono (o executor não para).
- **R16.** Anexar envia para a conversa de quando a pessoa pediu: trocar de conversa com o seletor aberto cancela. Mensagens que chegam com a janela sem foco são marcadas como lidas quando ela volta ao foco.
- **R17.** Clicar na citação de uma resposta deve rolar até a mensagem respondida e destacá-la; se ela ainda não está carregada, carregar as anteriores até achá-la (no máximo 20 blocos de 50) e avisar quando não a encontrar.
- **R18.** (novo) Quando a pessoa colar (Ctrl+V/⌘V) ou soltar arquivos
  na conversa, o Papeo deve pô-los numa prévia acima do campo da mensagem
  (miniatura das imagens, nome e tamanho; até 30, cada um até 100 MB), sem
  enviar; "Enviar" ou Enter envia um depois do outro para a conversa em
  que estão e, se houver texto escrito, a mensagem em seguida; "Cancelar"
  ou Esc esvazia a prévia. Imagem colada (sem nome próprio) sai com nome e
  hora. Texto colado que vem com a imagem do trecho (células de planilha)
  entra como texto.
- **R19.** (novo) Colar deve valer com o cursor no campo da mensagem e
  também sem campo em foco, quando o último clique foi no leitor (a pessoa
  clicou na conversa, ou voltou do recorte de tela); não vale dentro de
  outro campo, com um diálogo aberto ou com o leitor fora da tela.
- **R20.** (novo) Se o envio de um arquivo da prévia falhar, então o Papeo
  deve avisar e manter na prévia o que não foi (o que falhou e os
  seguintes) e o que entrou durante o envio; trocar de conversa esvazia a
  prévia, e uma falha depois da troca diz quantos não foram.

Relato (0.22.1): "quando eu coloco Ctrl+V [um recorte de tela] não vai, no
WhatsApp e no Talk; aí abro o aplicativo do Talk para mandar".

## Design

- **Colar e arrastar (R18–R20):** `src/lib/pendingFiles.ts` (teto, nome da
  imagem colada, de quem é o colar; puro) e `PendingFiles.svelte` (prévia),
  os mesmos do leitor do WhatsApp (spec 52, R47). Comando
  `talk_upload_bytes` (capability `default`; `api.ts`, `devMock.ts`): corpo
  cru com o cabeçalho `{id, token, name}` e os bytes; o backend grava num
  temporário do Papeo (`attachment::transfer_dir`) e segue pelo envio de
  arquivo de sempre (R15), apagando o temporário no fim. Nada persistido.
  Diferente do envio pelo seletor, os bytes colados passam pela memória (a
  janela e o corpo do pedido), como em `wa_upload_bytes`: até 100 MB por
  arquivo, um de cada vez.

- **Módulos:**
  - `papeo-core/src/talk.rs`: endereço base, conferência do servidor,
    leitura das respostas OCS (conversas, mensagens, sugestões), texto com
    os marcadores trocados, ordem da lista, detecção de mensagem nova.
  - `papeo-core/src/service.rs`: `Service.talk: Option<TalkAccount>`
    (`server`, `user`, `uid`), só para Nextcloud.
  - `src-tauri/src/talk.rs`: cliente HTTP (reqwest), Login Flow v2,
    comandos, vigia (um thread por conta), cache curto de fotos e
    miniaturas na memória.
  - `src-tauri/src/state.rs`: `reader()` inclui `talk`; o status e o
    contador reusam `MailLive` (mesmo mapa).
  - `src/lib/TalkReader.svelte`; `App.svelte` escolhe o leitor pelo tipo.
- **Dados persistidos:** `services.json` ganha `talk` (opcional,
  `serde(default)`, arquivo antigo lê igual). Entra no backup e na
  sincronização (sem a senha: em outro computador pede conectar de novo).
  Senha de app em `mail-secrets.json`/Gerenciador de Credenciais.
- **Comandos e permissões:** `talk_login`, `talk_login_cancel`,
  `talk_logout`, `talk_rooms`, `talk_messages`, `talk_wait`, `talk_send`,
  `talk_read`, `talk_react`, `talk_mentions`, `talk_avatar`,
  `talk_preview`, `talk_file`, `talk_upload` (capability `default`;
  `api.ts`, `devMock.ts`). Eventos `papeo://talk-login`,
  `papeo://talk-reveal` e `papeo://talk-rooms` (a lista que o vigia
  trouxe; a tela não consulta de novo).
- **Restaurar backup:** a senha de app continua se a cópia restaurada tem a
  mesma conta do Talk (servidor e usuário); se a conta some, a senha é
  revogada no servidor e apagada daqui.
- **Concorrência:** HTTP assíncrono fora da thread principal; o vigia é
  um thread com `Control` (geração) como o do IMAP; nunca segura
  `AppState::lock()` durante rede.
- **Segurança e privacidade:** só `https:`; senha de app só em cabeçalho
  `Authorization` para o próprio servidor; `token` de conversa e caminho de
  arquivo conferidos antes de virar URL; HTML nunca é usado (mensagens são
  texto; links viram clicáveis e abrem no navegador). Miniaturas são
  baixadas pelo backend com a senha e entregues como `data:`. Cliente só
  `https:` (sem redirecionar para `http:`); corpo lido aos pedaços até o
  teto (2 MB imagem, 200 MB arquivo), mesmo sem tamanho anunciado; cache de
  imagens até 20 MB. Cancelar o login vale desde o primeiro pedido; se a
  aprovação chega depois do cancelar, a senha nova é revogada.
- **Plataformas:** iguais (o cofre já cobre as duas).

## Tarefas

1. [x] Núcleo: tipos, leitura das respostas, marcadores, ordem — testes.
2. [x] Conta e cofre; Login Flow v2; desconectar.
3. [x] Comandos de conversa e mensagem; vigia e avisos.
4. [x] Leitor na interface (lista, chat, editor, menções, reações).
5. [x] Anexos (miniatura, abrir, salvar, enviar).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R2, R3 | testes `talk_base`, `login_urls_must_match` | não verificado (servidor real) | — |
| R2 (botões da tela de conectar) | `tests/talk-connect.test.mjs`; mock no navegador, 700 e 1280 px, temas claro e escuro | não verificado no app | não verificado no app |
| R5, R8 | testes de leitura das conversas e dos marcadores | não verificado | — |
| R6, R7, R9–R12 | não verificado no app | — | — |
| Segurança | revisão crítica independente (2 médios e 6 leves corrigidos: leitura com teto, backup que apagava a senha sem revogar, `https_only`, cancelar o login, marcar como lida na conversa errada, cache por bytes, `talk:` só no Nextcloud, botão e "desconectar" no leitor) | — | — |
| R13–R15 | `TalkReader.sendDraft`/`listen`/`react`; `talk::file`/`stream_to` | não verificado no app | — |
| R15 (envio) | testes `upload_sends_exactly_the_measured_bytes`, `upload_body_goes_with_content_length` (pedido real a servidor local: `Content-Length`, sem `chunked`, corpo idêntico) | ok (teste) | — |
| R16 | `TalkReader.attach`, foco da janela | não verificado no app | — |
| R17 | `TalkReader.jumpTo`; navegador com `devMock` (`?demo&abrir=svc-f`): citação fora do bloco carregado busca o anterior, rola e destaca; já carregada rola direto; Enter no foco; temas claro e escuro, 700 e 1280 px | não verificado (servidor real) | — |
| R18–R20 | `tests/pending-files.test.mjs` (teto, nome da imagem colada, de quem é o colar); mock no navegador (`?demo&abrir=svc-f`) | não verificado no app | não verificado no app |
