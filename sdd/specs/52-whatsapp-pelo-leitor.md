# 52 — WhatsApp pelo leitor do Papeo

- **Estado:** implementada (conferência com conta real no app nativo pendente para as etapas 4 a 7; macOS pendente)
- **Versão:** 0.26.0; R47 na 0.29.0
- **Relacionadas:** 01 (contas e sessões), 02 (notificações), 03 (resposta
  rápida), 05 (bloqueio), 11 (backup), 23 e 29 (o mesmo padrão "site ou
  leitor" no e-mail e no Talk)

## Problema

O WhatsApp no Papeo é o WhatsApp Web inteiro numa webview: centenas de MB
por conta, um processo de navegador por conta no Windows e avisos que
dependem da página estar carregada e acordada (hibernar a conta corta os
avisos). Quem só quer conversar, ser avisado e responder rápido paga o
custo do site o tempo todo.

## Fora do escopo

- Chamadas de voz e vídeo: o botão abre o site (como o Talk, spec 29 R10).
- Pagamentos e catálogo: pelo celular ou pelo site.
- Criar e administrar canais e comunidades (publicar no canal, quiz, criar
  comunidade, ligar grupos): pelo celular. Responder a um status, silenciar
  o status de um contato e "Amigos próximos" ou listas personalizadas de
  status: pelo celular.
- Abrir foto ou vídeo de visualização única: o WhatsApp só deixa no
  celular (o leitor mostra o aviso, como o WhatsApp Web).
- Levar a sessão do site para o leitor: são dispositivos vinculados
  diferentes; trocar pede vincular de novo.
- Backup e sincronização das chaves e do histórico: em outro computador,
  vincular de novo (como as sessões dos sites).
- API oficial do WhatsApp Business ou a interoperabilidade da UE (DMA):
  exigem acordo com a Meta e não servem para conta pessoal.

## Contexto técnico

O leitor é um cliente nativo do protocolo multi-dispositivo do WhatsApp
Web, pela biblioteca `whatsapp-rust` (MIT, porte do `whatsmeow`/Baileys;
cliente **não oficial**). O Papeo vira mais um "aparelho conectado" da
conta, como o WhatsApp Web. Usar cliente não oficial pode violar os termos
do WhatsApp e, em tese, levar à suspensão da conta; por isso é escolha
explícita, com aviso, e o site continua o padrão.

## Requisitos

### Etapa 1 — base nativa e medição

- **R1.** O crate `papeo-whatsapp` deve abrir uma sessão a partir de uma
  pasta própria da conta (chaves Signal e estado do protocolo em SQLite
  dentro dela) e entregar à aplicação eventos próprios do Papeo (QR, conta
  vinculada, conectado, desconectado, desvinculado, mensagem), sem expor os
  tipos da biblioteca.
- **R2.** O Papeo deve se anunciar como "Papeo" na lista de aparelhos
  conectados e nunca anunciar presença "disponível" sozinho (presença
  manual): só com uma conversa aberta no leitor e a janela à vista e em
  foco (como o WhatsApp Web, que o WhatsApp exige para mostrar "online" e
  "visto por último", R42); fora disso, e ao bloquear o app, fica
  indisponível e o celular continua recebendo as notificações.
- **R3.** O HTTP do protocolo (mídia, prévias) deve usar o `reqwest` com o
  TLS do sistema que o Papeo já usa, sem seguir redirecionamentos; nada de
  segundo cliente HTTP nem de `aws-lc`.
- **R4.** O texto de uma mensagem deve ser lido de todos os formatos de
  texto do protocolo (conversa, texto estendido, legenda de mídia, mensagem
  efêmera ou de visualização única embrulhada) e, sem texto, virar um
  resumo do tipo ("📷 Foto", "🎤 Áudio", "📄 Documento: nome"…).
- **R5.** O QR de vinculação deve virar SVG no próprio Rust (sem
  dependência na interface nem rede).
- **R6.** Um exemplo (`cargo run -p papeo-whatsapp --example medir --release`)
  deve vincular pelo QR no terminal e mostrar a memória do processo a cada
  10 s, para comparar com o site.

### Etapa 2 — "WhatsApp leve" (texto, avisos e resposta rápida)

- **R7.** Ao adicionar um WhatsApp, a pessoa escolhe "Abrir como": Site
  (marcado) ou Leitor do Papeo (experimental). Uma conta existente passa ao
  leitor, e volta ao site, pelo botão da barra (como e-mail e Talk).
- **R8.** Antes de vincular, o leitor deve mostrar o aviso de cliente não
  oficial (termos do WhatsApp) e só seguir com "Entendi, vincular".
- **R9.** Vincular deve mostrar o QR (renovado a cada código novo) com o
  passo a passo do celular; também deve aceitar vincular pelo número de
  telefone (código de 8 letras para digitar no celular). Cancelar encerra
  a tentativa.
- **R10.** Vinculada, a conta deve conectar sozinha ao abrir o Papeo, com
  reconexão automática; a situação (conectando, conectado, sem rede,
  desvinculado) aparece no leitor e na barra, como no Talk.
- **R11.** O leitor deve listar as conversas (nome, última mensagem, hora,
  não lidas), mais recentes primeiro, com busca por nome, a partir do
  histórico que o celular envia ao vincular e das mensagens que chegam.
- **R12.** Ao abrir uma conversa, mostrar as mensagens guardadas (as 50
  mais recentes, com as anteriores ao rolar), as novas chegando na hora;
  enviar texto (Enter envia, Shift+Enter quebra linha).
- **R13.** Mensagem nova de outra pessoa deve avisar (com o nome da
  conversa e, em grupo, de quem), respeitando não perturbe, silêncio da
  conta e o limite de 1,5 s (spec 02); o clique abre a conversa no leitor.
  Mensagens do histórico e as enviadas de outro aparelho não avisam.
- **R14.** O contador da conta deve ser a soma das não lidas das conversas;
  abrir a conversa com a janela em foco zera a dela e envia o "lido" ao
  WhatsApp (confirmações de leitura seguem a configuração da conta no
  celular).
- **R15.** A resposta rápida (spec 03) e "Lembrar em 1 h" devem funcionar
  com a conta no leitor, respondendo pela conexão nativa (sem página).
- **R16.** As conversas e mensagens ficam guardadas só na pasta da conta,
  com teto: 500 conversas e 500 mensagens por conversa (as mais antigas
  saem). Nada disso entra no backup, na sincronização nem no diagnóstico.
- **R17.** Remover a conta ou "Desvincular" deve desvincular o aparelho no
  WhatsApp (melhor esforço) e apagar a pasta da conta. Se o celular
  desvincular o Papeo, o leitor deve apagar as chaves e pedir para vincular
  de novo. A [spec 62](62-central-e-comunicacao.md) mantém uma reserva
  para registrar a revogação se não for possível criar um arquivo.
  Se todos os meios falharem, o leitor deve avisar que o vínculo pode
  continuar ativo, ocultar os dados e permitir repetir a remoção.
- **R18.** Com o app bloqueado (spec 05), nada de prévia sai do backend
  (lista, mensagens, avisos com texto), como no Talk.

### Etapa 3 — cliente completo

- **R19.** Mídia recebida: foto e figurinha mostram miniatura; clicar abre
  em tamanho cheio (baixada e decifrada pelo backend, teto de 100 MB) na
  visualização do Papeo; vídeo, documento e áudio baixam para Downloads ou
  abrem no app do sistema; áudio (mensagem de voz) toca no leitor.
- **R20.** Enviar arquivo: foto (como imagem, com legenda opcional) e
  qualquer outro arquivo (como documento), até 100 MB, pela conversa aberta.
- **R21.** Responder citando (a mensagem citada aparece acima da resposta;
  clicar rola até ela quando está carregada) e reagir com emoji (e tirar a
  reação); reações recebidas aparecem sob a mensagem.
- **R22.** Grupos mostram o nome do grupo (buscado no WhatsApp e guardado)
  e, em cada mensagem, quem enviou (nome de exibição ou número).
- **R23.** Mensagens apagadas para todos viram "Mensagem apagada";
  editadas mostram o texto novo e "editada".
- **R24.** Fotos dos contatos e grupos aparecem na lista (baixadas sob
  demanda, cache só na memória, teto de 20 MB).
- **R25.** O botão de chamada abre a conta pelo site (o leitor não faz
  chamadas).

### Etapa 4 — organizar, minhas mensagens e do Papeo

Organizar (o que já existe no WhatsApp, sincronizado com o celular nos
dois sentidos):

- **R26.** Arquivar e desarquivar uma conversa. Arquivadas saem da lista e
  ficam em "Arquivadas", no topo da lista, com o número delas; mensagem
  nova numa arquivada segue a escolha do WhatsApp ("manter conversas
  arquivadas"): sem ela, a conversa volta para a lista; antes de o
  WhatsApp informar a escolha, vale o padrão dele (manter).
- **R27.** Fixar e desafixar (até 3, como no WhatsApp); fixadas ficam no
  topo da lista, na ordem em que foram fixadas.
- **R28.** Trancar e destrancar uma conversa. Trancada (no celular ou no
  Papeo) sai da lista e vai para "Trancadas", que só abre depois do PIN do
  Papeo ou da autenticação do sistema (spec 05) e fecha de novo quando o
  app bloqueia ou depois de 10 min; o aviso de mensagem nova numa trancada
  não mostra nome nem texto, e o contador a conta sem dizer qual. Sem
  método de confirmação (sem PIN nem autenticação do sistema), trancar
  pede para criar um PIN. Com "Trancadas" fechada, a trancada nunca conta
  como lida e abrir pelo aviso pede a confirmação antes; a tranca vale
  também para conversa ainda sem mensagem aqui e continua quando o
  WhatsApp junta o LID ao número.
- **R29.** Marcar como não lida e como lida.
- **R30.** Silenciar pelo Papeo (8 horas, 1 semana, sempre) e reativar.
- **R31.** Apagar a conversa (sai da lista daqui e do celular) e limpar a
  conversa (a conversa e as favoritas ficam), com confirmação.
  Se uma origem estiver ilegível, o leitor deve aguardar a recuperação
  para filtrar as favoritas sem descartar as mensagens novas.

Minhas mensagens:

- **R32.** Editar uma mensagem de texto própria até 15 min depois do envio;
  ela fica com "editada" aqui e no celular de quem recebeu.
- **R33.** Apagar para todos (mensagem própria, até 2 dias depois do envio)
  e apagar só para mim (qualquer mensagem), com confirmação.
- **R34.** Encaminhar uma mensagem (texto ou mídia, sem enviar o arquivo de
  novo) para uma ou mais conversas; a mensagem chega com "Encaminhada".
  Mídia antiga pode já ter saído do servidor do WhatsApp; aí quem recebe
  não consegue baixá-la (limite do WhatsApp).
- **R35.** Favoritar e desfavoritar uma mensagem (sincronizado); a conversa
  filtra as favoritas guardadas aqui (até 500 por conversa).

Do Papeo (o que o WhatsApp não faz):

- **R36.** O painel do contato do Papeo (notas e tarefas ligadas à
  conversa, o mesmo dos sites) abre para a conversa aberta no leitor.
- **R37.** Lembrar depois: adiar uma conversa (1 hora, hoje à noite,
  amanhã de manhã, próxima semana); na hora, ela volta ao topo como não
  lida e com aviso, e fica no topo até ser lida. Fica só neste
  computador.
- **R38.** Começar uma conversa nova pelo número (com código do país), com
  aviso quando o número não tem WhatsApp; se nada for enviado, ela sai da
  lista ao trocar de conversa.

### Etapa 5 — o resto do WhatsApp

- **R39.** Fotos e figurinhas aparecem na conversa na imagem de verdade
  (não só a miniatura embutida, que pode faltar): baixadas sozinhas quando
  entram na tela, com a miniatura borrada (ou um quadro do tamanho certo)
  enquanto baixam. Vídeo e documento mostram a miniatura que vier.
  Mídia baixada fica num cache em disco da conta (teto de 500 MB; as
  menos usadas saem primeiro), apagado ao desvincular. Mídia que expirou no
  servidor é pedida de novo ao celular de quem mandou.
- **R40.** Vídeo toca no leitor (com "Salvar"), sem abrir outra janela,
  até 16 MB; maior abre fora, como antes.
- **R41.** Minhas mensagens mostram a situação: enviando, enviada (✓),
  entregue (✓✓) e lida (✓✓ em destaque), pelos recibos do WhatsApp. A
  situação só avança; em grupo, como no R52.
- **R42.** O cabeçalho mostra "digitando…", "gravando áudio…" e "online" ou
  "visto por último" (quando a pessoa permite); escrever no leitor avisa
  "digitando" ao outro lado.
- **R43.** Menções em grupo: "@" mostra o nome da pessoa citada; escrever
  "@" sugere os participantes e a mensagem sai com a menção.
- **R44.** Enquetes: opções e votos aparecem; votar e trocar o voto.
- **R45.** Localização (nome, endereço e "Abrir no mapa", no navegador) e
  contato (nome e números, com "Conversar").
- **R46.** Buscar nas mensagens guardadas da conversa (texto, legenda,
  nome do arquivo, título do link e opções de enquete; até 50 resultados,
  das mais novas), com ir para o resultado.
- **R47.** (alterado) Enviar arrastando e soltando, colando uma imagem e
  vários arquivos de uma vez (até 30, cada um até 100 MB; legenda só numa
  foto sozinha); seletor de emoji no editor. O que é colado ou solto fica
  numa prévia acima do campo (miniatura, nome, tamanho) e só sai com
  "Enviar" ou Enter; Esc ou "Cancelar" esvazia; texto que não virou legenda
  sai como mensagem em seguida; o que falhar continua na prévia; trocar de
  conversa esvazia. Colar vale também sem campo em foco, quando o último
  clique foi no leitor (como no Talk, spec 29 R18–R20). Com arquivos na
  prévia não dá para começar a editar uma mensagem, e editando o colar
  segue como texto; sem conexão, "Enviar" avisa e mantém a prévia.
- **R48.** Gravar e enviar mensagem de voz pelo microfone (cancelar antes
  de enviar; até 15 min, quando a gravação pausa e espera enviar ou
  cancelar, sem sair sozinha), onde a janela grava WebM/Opus (o Papeo passa
  para Ogg/Opus, o formato do WhatsApp, sem reencodar); sem isso, o botão
  não aparece. Gravando, o outro lado vê "gravando áudio…". Fechar o
  leitor ou trocar de conversa com o pedido do microfone aberto não grava.
- **R49.** Dados da conversa: foto, nome, número e recado do contato;
  participantes do grupo (administradores marcados); fotos, documentos e
  links guardados da conversa; bloquear e desbloquear o contato; sair do
  grupo.
- **R50.** Prévia de link que vem na mensagem (título, descrição e imagem
  pequena); mensagens temporárias mostram o prazo na conversa e as
  enviadas daqui (texto, arquivo, voz, encaminhada e resposta rápida)
  seguem o prazo; visualização única mostra "abra no celular" e nada do
  conteúdo (texto, miniatura ou mídia) fica guardado.

### Etapa 6 — grupos, enquete e perfil

- **R51.** Criar enquete na conversa: pergunta (até 255 caracteres), de 2 a
  12 opções sem repetir (até 100 caracteres cada) e "permitir várias
  respostas". A enquete criada aparece na conversa e recebe votos como as
  outras (R44). Limite: em conversa com temporárias, a enquete criada daqui
  não leva o prazo (a biblioteca não passa o prazo na criação).
- **R52.** Em grupo, minha mensagem fica "entregue" quando todos os outros
  participantes receberam e "lida" quando todos leram, como no WhatsApp. O
  tamanho do grupo vem do WhatsApp (ao conectar, ao abrir os dados e, na
  falta dele, numa consulta ao chegar um recibo); quando entra ou sai
  gente, o tamanho é esquecido e o próximo recibo pede o novo. Sem o
  tamanho, fica "enviada". Vale para as 20 últimas mensagens minhas de
  grupos com até 256 outros participantes; nas mais antigas e nos grupos
  maiores, fica como estava.
- **R53.** Meu perfil: ver e mudar o nome (até 25 caracteres), o recado
  (até 139) e a foto (recortada quadrada no leitor, em JPEG até 640 × 640
  px), ou tirar a foto. Mudar o nome não deixa o Papeo "disponível" (R2).
- **R54.** Grupo novo: nome (até 100 caracteres) e participantes
  escolhidos das conversas ou pelo número (até 256). A conversa do grupo
  abre; quem não pôde entrar (por privacidade, por exemplo) aparece no
  aviso.
- **R55.** Dados do grupo: quem pode editar (administrador, ou todos quando
  o grupo deixa) muda nome, descrição e foto. O administrador liga ou
  desliga "só administradores enviam mensagens", "só administradores editam
  os dados" e "aprovar quem entra". Mensagens temporárias (desligadas, 24
  horas, 7 dias ou 90 dias) mudam pelos dados de qualquer conversa (no
  grupo, quem pode editar).
- **R56.** Participantes (administrador): adicionar (das conversas ou pelo
  número), remover (com confirmação), tornar administrador e tirar de
  administrador; quem não pôde ser adicionado aparece no aviso.
- **R57.** Link de convite (administrador): ver, copiar e redefinir (o
  antigo para de funcionar; com confirmação). Entrar num grupo por link:
  o leitor mostra nome, descrição e tamanho antes de entrar; com aprovação,
  avisa que o pedido foi enviado.
- **R58.** Pedidos para entrar (administrador de grupo com aprovação):
  lista com aprovar e recusar.
- **R59.** Mudanças feitas por outros (nome, descrição, temporárias,
  configurações, participantes) aparecem na lista e nos dados abertos sem
  recarregar.

### Etapa 7 — status, canais e comunidades

- **R60.** Ver status: a aba "Status" do leitor lista os contatos com
  status das últimas 24 horas, os não vistos primeiro. Abrir um contato
  mostra os status dele em ordem (texto sobre fundo colorido, foto ou
  vídeo, com legenda), avançando sozinho (6 s; vídeo até o fim), com
  anterior, próximo, pausar e fechar pelo mouse e pelo teclado. Ver um
  status avisa quem postou, como no celular. Status apagado por quem postou
  some; passadas 24 horas, também. Status de contato com conversa trancada
  só aparece com "Trancadas" aberta (R28). Status não gera aviso.
- **R61.** Publicar status: texto (até 700 caracteres, fundo em uma de 8
  cores), foto ou vídeo (até 16 MB e 60 s) com legenda (até 700). Quem
  recebe segue a privacidade de status escolhida no celular: "Meus
  contatos" (a agenda que o celular sincroniza), "Meus contatos, exceto…" ou
  "Compartilhar só com…". Antes de publicar, o leitor diz qual é a
  privacidade e para quantas pessoas vai. O Papeo não publica (e diz por
  quê) quando a privacidade ainda não chegou do celular, quando é "Amigos
  próximos" ou lista personalizada, ou quando falta a agenda para "Meus
  contatos" e "exceto"; na falta da agenda, pede ao celular uma vez por
  sessão. Nunca vai para quem a privacidade exclui nem para contato
  bloqueado (sem a lista de bloqueados, não publica); quem recebe é decidido
  depois de enviar o arquivo, logo antes de publicar. Contato apagado no
  celular sai da agenda do Papeo quando o celular manda a agenda inteira.
- **R62.** Meus status: os meus das últimas 24 horas (publicados pelo
  Papeo ou pelo celular), com quem viu (nome e hora; quem tem conversa
  trancada só aparece com "Trancadas" aberta). Apagar um status
  publicado pelo Papeo o tira de quem recebeu, como no celular (com
  confirmação); o publicado pelo celular se apaga pelo celular.
- **R63.** Canais: a aba "Canais" lista os que sigo (nome, foto, selo de
  verificado, seguidores, silenciado). Abrir mostra as 30 publicações mais
  recentes e mais 30 ao chegar ao topo: texto, foto, vídeo e enquete, com
  as reações contadas e a minha marcada. Publicações novas e mudanças nas
  contagens chegam enquanto o canal está aberto. Foto inteira baixa ao
  aparecer; vídeo, só ao tocar. Nada de canal fica guardado no
  computador.
- **R64.** Em canal: reagir a uma publicação (escolher, trocar ou tirar a
  minha reação) e votar em enquete (escolher, trocar ou tirar o voto; mais
  de uma opção quando a enquete deixa).
- **R65.** Seguir canal pelo link (`https://whatsapp.com/channel/<código>`;
  o leitor mostra nome, descrição, seguidores e selo antes), deixar de
  seguir (com confirmação) e silenciar ou reativar.
- **R66.** Comunidades: a aba "Comunidades" lista as comunidades de que
  participo. Abrir uma mostra os grupos dela (avisos primeiro); os que já
  participo abrem a conversa, os outros têm "Entrar" (com aprovação, avisa
  que o pedido foi enviado). Grupo com conversa trancada só aparece com
  "Trancadas" aberta.

## Perguntas

- [x] O site continua padrão? Sim: o leitor é experimental e opcional
  (pedido do Ygor, 2026-12-08).

## Design

- **Módulos:**
  - `crates/papeo-whatsapp` (novo, sem Tauri): `session.rs` (abre a
    sessão, liga o `Bot` com SQLite, transporte WebSocket com rustls/ring,
    HTTP próprio, presença manual, nome "Papeo"), `http.rs` (adaptador
    `reqwest`), `content.rs` (texto e resumo de cada tipo de mensagem,
    citação, reação, apagada, editada), `event.rs` (eventos do Papeo),
    `qr.rs` (SVG), `store.rs` (conversas e mensagens guardadas, com teto,
    gravação atômica; chave estável da conversa: LID e número viram a
    mesma conversa quando o WhatsApp informa os dois).
  - `papeo-core/src/service.rs`: `Service.whatsapp_reader: bool`
    (`serde(default)`, só no tipo WhatsApp), `Service::wa_reader()`.
  - `src-tauri/src/whatsapp.rs`: uma sessão por conta no runtime do Tauri,
    comandos, eventos para a tela, avisos (`notify::deliver`), contador
    (`AppState.wa: HashMap<String, MailLive>`), desvincular.
  - `src-tauri/src/state.rs`: `reader()` inclui `wa_reader()`; o contador e
    a situação reusam `MailLive`.
  - `src/lib/WhatsAppReader.svelte` (lista, conversa, editor, vincular),
    `src/lib/whatsapp/format.ts` (nome da conversa e resumos, os mesmos
    do `whatsapp::summary`), `src/lib/whatsapp/mock.ts` (`pnpm dev`);
    `App.svelte` e `DetachedReader.svelte` escolhem o leitor pelo tipo;
    `AddServiceDialog.svelte` ganha "Abrir como" para o WhatsApp (Site
    marcado); `Topbar.svelte` troca site/leitor
    (`ServiceView.whatsappReader` separa "Abrir no leitor" de "Voltar ao
    leitor").
- **Dados persistidos:** `services.json` ganha `whatsapp_reader` (ausente =
  site; `false` não é gravado; arquivo antigo lê igual; entra no backup,
  sem as chaves). Pasta `sessions/<session>/papeo-whatsapp/` (dentro da
  pasta da sessão da conta, também no macOS) com `wa.db` (chaves e estado
  do protocolo, da biblioteca), `linked` (marca de conta vinculada) e
  `chats.json` + `msgs/<hash>.json` (conversas e mensagens do Papeo). Acima
  de 128 mensagens, a spec 62 grava um manifesto e blocos em
  `msgs/<hash>.parts/`. A versão anterior pode não ler os blocos. Fora
  do backup e da sincronização. Sai junto com a pasta da sessão
  (`sessions::remove_later`: remover a conta, apagar os dados, "Esqueci o
  PIN") e ao desvincular.
- **Comandos e permissões:** `wa_state`, `wa_link`, `wa_link_cancel`,
  `wa_unlink`, `wa_use_site` (volta ao site de vez, as chaves ficam),
  `wa_chats`, `wa_messages`, `wa_open` (conversa à vista, para não contar
  como não lida), `wa_send`, `wa_read`, `wa_react`,
  `wa_media`, `wa_upload`, `wa_avatar` (capability `default`; `api.ts`,
  `devMock.ts`). Eventos `papeo://wa-state` (situação e QR),
  `papeo://wa-chats` (lista mudou), `papeo://wa-message` (mensagem nova
  na conversa) e `papeo://wa-reveal` (abrir conversa pelo aviso).
- **Concorrência:** a sessão roda em tarefas do runtime assíncrono; o
  estado do Papeo só é travado por um instante (gravar situação/contador),
  nunca durante rede ou disco; o guarda das mensagens tem `Mutex` próprio,
  nunca pego junto com o do estado. Parar, apagar e começar a sessão de uma
  conta passam por uma trava assíncrona da pasta; a limpeza é marcada
  antes de a tela saber do "desvinculado", e vincular de novo espera por
  ela.
- **Segurança e privacidade:** as chaves ficam em SQLite sem cifra na
  pasta do app (o mesmo nível do IndexedDB do WhatsApp Web na webview).
  Nada de conteúdo em log nem no diagnóstico. A chave de conversa
  (`jid`) é conferida antes de virar nome de arquivo (hash) ou alvo de
  envio. Mídia só de `https://` dos servidores do WhatsApp, sem
  redirecionamento, com teto de bytes. Mensagens são texto (nunca HTML);
  links abrem no navegador.
- **Etapa 3 (cliente completo):**
  - `session.rs`: `download` (mensagem guardada → bytes, com teto),
    `send_text` com citação opcional (`build_quote_context_with_info`; a
    citada vem da mensagem guardada ou, em texto, do próprio texto),
    `send_file` (envia ao CDN com `upload` e manda foto ou documento),
    `react` (`MessageRef` + `send_reaction`; emoji vazio tira), `groups`
    (`list_participating`: nome de cada grupo) e `picture` (prévia da foto,
    `pictures().lookup`). `http.rs` ganha `get_small` (só `https:`, teto).
  - Mídia: `wa_media(id, chat, msg, mode)`: `view` abre na visualização do
    Papeo (`attachment::show_bytes`: imagem, figurinha, vídeo mp4, PDF,
    Office) e, sem visualização, salva em Downloads; `save` salva em Downloads; `data`
    devolve `data:` para a tela (áudio que toca no leitor e figurinha que
    aparece sozinha; só áudio, figurinha e foto, até 16 MB, com tipo de
    conteúdo fixo pelo tipo da mensagem). Teto de 100 MB; depois de baixar,
    a conta é conferida de novo (bloqueio, "Esqueci o PIN", conta fora do
    leitor) antes de abrir, salvar ou devolver. Áudio que a janela não toca
    (Ogg/Opus no WKWebView) oferece "Salvar em Downloads".
  - Enviar arquivo: `wa_upload(id, chat, path, caption?, quote?)` (o caminho vem do
    diálogo do sistema na tela, como no Talk): até 100 MB; `.jpg`, `.jpeg`,
    `.png` e `.webp` como foto (legenda opcional), o resto como documento;
    sem miniatura gerada (o WhatsApp mostra a foto ao baixar). A mensagem
    enviada fica guardada com a mídia para abrir depois.
  - Citação: `wa_send(id, chat, text, quote?)`; reação:
    `wa_react(id, chat, msg, emoji)`; a própria reação fica com `sender`
    vazio (a tela marca como "minha").
  - Grupos: nomes de `list_participating` ao conectar e quando chega
    mensagem de grupo sem nome (no máximo uma consulta a cada 5 min).
  - Fotos: `wa_avatar(id, chat)` devolve `data:` da prévia (teto de 1 MB
    cada), com cache só na memória por conta (até 20 MB; passou, esvazia)
    e sem nova consulta à mesma conversa por 1 h quando não há foto.
  - Silenciar: `MuteUpdate` e o histórico (`mute_end_time`) gravam
    `muted_until` (milissegundos do WhatsApp viram segundos; sem fim =
    para sempre).
  - Chamada: o botão no cabeçalho da conversa abre o site da conta
    (`onsite`).
  - Tela: ações "Reagir" e "Responder" acima do balão ao passar o mouse ou
    com o foco (o mesmo padrão do Talk, sem cobrir o "Salvar" dos
    arquivos); reação própria destacada e clicável para tirar; barra
    "respondendo" no editor (Esc cancela); clipe para enviar arquivo (numa
    foto, o rascunho vira a legenda); fotos de perfil pedidas quando a
    conversa aparece na tela.
- **Etapa 6 (grupos, enquete e perfil):**
  - Comandos: `wa_poll_create` (enquete pela biblioteca, que devolve o
    segredo e quem criou; guardada como as recebidas), `wa_profile` e
    `wa_profile_set` (nome, recado, tirar a foto), `wa_photo_bytes` (corpo
    cru como `wa_upload_bytes`: JPEG até 1 MB, do próprio perfil ou do
    grupo), `wa_chat_set` (nome, descrição, só administradores enviam ou
    editam, aprovar quem entra, tirar a foto do grupo; temporárias em
    qualquer conversa), `wa_group_create`, `wa_group_members` (adicionar,
    remover, promover, rebaixar, aprovar e recusar pedidos; até 256 por
    vez; devolve quem falhou e o código), `wa_group_invite` (link; redefinir),
    `wa_group_requests` e `wa_group_join` (prévia do grupo pelo link e
    entrar). Todos recusados com o app bloqueado, fora do leitor e em
    conversa trancada com "Trancadas" fechada; os de grupo só em `@g.us`;
    participantes só como pessoa (número ou LID, 5 a 20 dígitos).
  - "Lida por todos" (R52): o recibo de grupo traz quem recebeu ou leu
    (pelo número quando vem junto; o LID conhecido vira número, para a
    mesma pessoa contar uma vez); a mensagem guarda esses participantes
    (só as 20 últimas minhas, só até todos, no máximo 256; nunca vão à
    tela) e o grupo guarda `size` (participantes, com a própria conta).
    Entregue/lida quando os outros (`size - 1`) chegam lá. Cada grupo
    guarda na memória quando o tamanho dele foi esquecido; resposta pedida
    antes disso é descartada (uma consulta lenta não grava tamanho velho).
    Uma consulta do tamanho por grupo de cada vez, marcada em voo: a
    biblioteca junta consultas iguais, e a segunda levaria a resposta da
    primeira; os dados da conversa abertos durante uma consulta em voo não
    gravam o tamanho.
  - Grupo novo (R54): a resposta de criar não diz quem a privacidade
    barrou (a biblioteca não lê o `error` do participante), então o Papeo
    consulta o grupo logo depois e compara com os pedidos; sem a consulta,
    não avisa ninguém e o tamanho vem depois.
  - `Event::GroupUpdate`: nome, descrição, temporárias, configurações e
    participantes atualizam a conversa (nome, prazo, tamanho) e avisam a
    tela (`papeo://wa-group`, só de conversa à vista: nunca de trancada
    fechada).
  - Nome do perfil: a biblioteca manda uma presença com o nome; sem a
    conversa à vista no leitor, o Papeo manda "indisponível" logo depois
    (R2).
- **Etapa 7 (status, canais e comunidades):**
  - Status recebidos chegam como mensagens de `status@broadcast`
    (`is_status_stanza`), com o conteúdo lido como nas conversas; o recibo
    de quem viu o meu chega como recibo de `status@broadcast` com o
    participante. Ficam em `status.json` (até 500, só das últimas 24 h,
    podados ao abrir e ao gravar): id, autor, hora, tipo, texto, cor de
    fundo, legenda, se vi, e a mensagem codificada para baixar a mídia
    (nunca vai à tela); os meus guardam também os destinatários (LID) e
    quem viu. Visto: `mark_as_read` em `status@broadcast` com o autor (a
    biblioteca faz como o WhatsApp Web). Apagado pelo autor (protocolo de
    revogação) sai da lista.
  - Publicar (R61): a privacidade vem de `status().audience()` (sincronizada
    do celular; `None` = ainda não chegou). "Meus contatos" usa a agenda:
    `ContactUpdate`/`ContactRemoved` guardados em `chats.json`
    (`contacts`: número, LID e nome, até 10 000); sem agenda, o Papeo pede
    `resync_app_state` da coleção `critical_unblock_low` em modo
    `Snapshot`, uma vez por sessão. Os destinatários e a lista "exceto"
    viram LID pelo mapa da biblioteca (`get_lid_pn_entry`) e a exclusão é
    feita em LID e por qualquer endereço em comum; contato sem LID
    conhecido não recebe, e alguém da lista "exceto" sem LID conhecido faz
    recusar (não dá para garantir que fica de fora). "Compartilhar só com"
    usa só a lista do celular. "Amigos próximos" e listas personalizadas:
    recusa. Mais de 5 000
    destinatários: recusa. Foto: JPEG gerado no leitor (até 1600 px) com
    miniatura; vídeo: MP4 com miniatura e duração lidas no leitor; envio
    pelo corpo cru (como `wa_upload_bytes`). Apagar (R62) usa
    `status().revoke` com os destinatários guardados.
  - Canais (R63–R65): `newsletter()`: `list_subscribed`, `get_messages`
    (30 por vez, `before` pelo `server_id`), `get_my_addons` (minha reação e
    meu voto), `send_reaction` e `send_poll_vote` (pelo `server_id`; voto
    pelo hash SHA-256 da opção), `get_metadata_by_invite`, `join`, `leave`,
    `set_admin_mute`. Com um canal aberto, `subscribe_live_updates` e
    renovação antes de vencer; `Event::NewsletterLiveUpdate` traz contagens
    e publicações novas chegam em `Event::Messages` do servidor
    `newsletter`; tudo vai à tela pelo evento `papeo://wa-channel`, só do
    canal aberto. Mídia de canal não é cifrada: baixa por
    `DownloadParams::plaintext` (caminho, SHA-256 e tamanho da mensagem).
    Foto do canal pela `preview_url` (ou `picture_url`; só `https` de
    `*.whatsapp.net` ou `*.cdninstagram.com`, até 1 MB), em cache como as
    fotos de conversa. As opções das enquetes ficam na memória da conta
    (até 2000) para contar os votos ao vivo, que chegam pelo hash.
  - Comunidades (R66): `groups().list_participating()` já traz a hierarquia
    (`Community`, `Subgroup { parent, kind }`); os grupos da comunidade vêm
    de `community().get_subgroups` (avisos e geral marcados); entrar por
    `join_subgroup` (com aprovação, erro `MembershipApprovalRequired` =
    pedido enviado).
  - Comandos: `wa_statuses`, `wa_status_seen`, `wa_status_media`,
    `wa_status_audience`, `wa_status_post` (corpo cru), `wa_status_delete`,
    `wa_channels`, `wa_channel_messages`, `wa_channel_watch` (`on`: escuta
    o canal; fechar só vale para o canal escutado, para um "fechar"
    atrasado não desligar o canal aberto depois), `wa_channel_act` (reagir,
    votar, seguir, deixar de seguir, silenciar), `wa_channel_preview`,
    `wa_channel_media`, `wa_channel_picture`, `wa_communities`, `wa_community_groups` e `wa_community_join`. Todos
    recusados com o app bloqueado e fora do leitor; status de contato com
    conversa trancada e grupo trancado fora da resposta com "Trancadas"
    fechada. Eventos `papeo://wa-status` (status mudaram) e
    `papeo://wa-channel`.
- **Revisão crítica independente (etapas 1–3, 2026-12-08):** 1
  bloqueante, 1 importante e 11 menores; corrigidos:
  - edição e "apagar para todos" só do autor da mensagem (a biblioteca não
    confere; um contato ou membro reescrevia mensagens alheias). Apagada
    por administrador de grupo continua à vista no Papeo (limite aceito);
  - desvincular (ou o celular desvincular) e vincular logo depois não
    apaga mais a vinculação nova (trava da pasta);
  - a sessão que já não é da conta não grava conversas (não recria a pasta
    apagada); envio, arquivo e resposta rápida que terminam depois de
    desvincular ou "Esqueci o PIN" não voltam ao guarda; reação que termina
    com o app bloqueado não devolve conteúdo;
  - arquivo enviado lido no máximo até o teto; endereço inválido na
    resposta rápida é recusa certa; "lido" automático só de mensagem nova
    e nenhum "lido" sem não lidas; soma de não lidas sem estouro; reação de
    membro pelo LID e pelo número conta uma vez;
  - QR vai à tela como `data:image/svg+xml;base64` num `<img>` (nada de
    `{@html}` com dado de evento);
  - conversa aberta que some da lista (juntada à do número) volta à lista;
    envio que falha depois de trocar de conversa oferece "Copiar o texto".
  - Não mudou: histórico sem `mute_end_time` não tira o silêncio de
    conversa existente (o dessilenciar chega por `MuteUpdate`).
  - Reconferência das correções: 1 importante e 6 menores; corrigidos a
    resposta rápida sem "lido" (agora lê antes de guardar a enviada), a
    gravação de sessão velha no meio do laço, a ordem das limpezas (marcada
    na hora do pedido, `Cleanup`), parar a sessão com prazo de 10 s,
    desvincular durante a conexão (a sessão que conectava faz o logout) e
    "Copiar o texto" sem área de transferência (o texto aparece no aviso).
    Limite aceito: edição de mensagem do histórico guardada pelo número que
    chega só pelo LID é recusada (falha segura).
- **Revisão crítica independente (etapa 6, 2026-12-08):** 1 provável
  bloqueante e 6 menores; corrigidos:
  - grupo novo avisa quem ficou de fora pela consulta depois de criar, com
    o tamanho real (antes, quem a privacidade barrou contava como dentro);
  - "lida por todos": a mesma pessoa pelo LID e pelo número conta uma vez;
    tamanho pedido antes de entrar ou sair gente é descartado; rajada de
    entradas e saídas não vira rajada de consultas; listas limitadas às 20
    últimas mensagens minhas e a grupos de até 256 outros, e recibo
    repetido não regrava o arquivo;
  - mudar o nome com a conversa aparecendo no meio volta a anunciar
    "disponível";
  - foto do grupo escolhida antes de trocar de conversa não vai para a
    outra; mudar participantes com o app travado no meio não devolve
    nomes;
  - link de convite com o endereço em maiúsculas ou com `www.`.
  - Não mudou: contato só pelo LID sem número conhecido não entra no
    grupo novo (a biblioteca exige o número; a recusa é a mensagem dela).
  - Reconferência das correções: nenhum bloqueante, 4 menores. Corrigidos
    a consulta juntada pela biblioteca (uma por grupo, marcada em voo) e o
    descarte por grupo (antes, entrar gente num grupo descartava as
    respostas de todos). Limite aceito: se a consulta logo depois de criar
    o grupo falhar, o aviso não lista ninguém de fora (sem como saber) e o
    tamanho vem no próximo recibo.
- **Revisão crítica independente (etapa 7, 2026-12-08):** nenhum
  bloqueante, 6 importantes e 9 menores; corrigidos:
  - privacidade do status: lista personalizada escolhida recusa; contatos
    bloqueados nunca recebem (lista pedida a cada publicação; sem ela,
    recusa); a lista "exceto" vai inteira (antes cortada em 10 000); o
    envio declara a privacidade usada (`allowlist`, `denylist` ou
    `contacts`, como o WhatsApp Web); o arquivo sobe antes e quem recebe é
    decidido logo antes de publicar;
  - agenda: contato que sai pelo LID tira também o guardado pelo número; a
    cópia inteira da agenda (`from_full_sync`) tira, 10 s depois do último
    contato dela, quem não veio (apagado no celular com o Papeo desligado);
  - "Trancadas": autor de status guardado pelo LID passa ao número quando o
    par é aprendido; status, quem viu, grupos e a contagem de grupos da
    comunidade conferem a trava por qualquer endereço da pessoa; o autor
    que apaga pelo LID ou pelo número acha o status;
  - status publicado fica guardado (para apagar) mesmo se a tela não puder
    receber a resposta; status passados de 24 h saem também ao abrir e ao
    gravar (a mensagem codificada não fica no disco);
  - canal: vídeo não baixa nem toca sozinho; no máximo 24 fotos e vídeos
    inteiros na memória da tela; a escuta ao vivo volta sozinha depois de
    bloquear e desbloquear o app; foto de canal só para endereço de canal e
    só de servidor com letras, números, `-` e `.`;
  - novo status: o tipo não troca enquanto o vídeo é lido.
  - Não mudou: ver um status manda o "lido" mesmo com a confirmação de
    leitura desligada (a biblioteca faz como o WhatsApp Web; conferir com
    conta real).
  - Reconferência das correções: nenhum bloqueante, 1 importante e 3
    menores. A cópia inteira da agenda não tem sinal de fim (a biblioteca
    só repete o que o servidor tem): agora só tira contatos se trouxe pelo
    menos metade da agenda guardada, e a queda da conexão no meio a
    descarta; "visto" e "apagado pelo autor" acham o status guardado pelo
    LID com o par já conhecido. Limite aceito: bloqueado conhecido só pelo
    número, sem LID, não é excluído de um contato da agenda conhecido só
    pelo LID (a agenda do celular traz os dois).
- **Plataformas:** iguais; a biblioteca não é testada oficialmente em
  Windows e macOS (só Linux), então a conferência no app nativo nas duas é
  obrigatória antes de sair da fase experimental.

## Tarefas

1. [x] Etapa 1: crate `papeo-whatsapp` (sessão, HTTP, conteúdo, eventos,
   QR), testes do conteúdo e do QR, exemplo `medir` (R1–R6).
2. [x] Etapa 2: conta no leitor, vincular, lista, conversa, texto, avisos,
   contador, resposta rápida, desvincular e remoção (R7–R18).
3. [x] Etapa 3: mídia, envio de arquivo, citação, reações, grupos,
   apagadas/editadas, fotos (R19–R25).
4. [x] Correção da etapa 3 (antes da 4): fotos na imagem de verdade, com
   cache em disco e mídia expirada pedida de novo (R39).
5. [x] Etapa 4: organizar (R26–R31), minhas mensagens (R32–R35), do Papeo
   (R36–R38).
6. [x] Etapa 5: o resto (R40–R50).
7. [x] Etapa 6: grupos, enquete e perfil (R51–R59).
8. [x] Etapa 7: status, canais e comunidades (R60–R66).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R4, R5 | testes `content::*`, `event::*`, `qr::*`, `session::*` (13) | clippy cruzado ok | ok (teste) |
| R2, R3 | `session.rs` (presença manual, `with_os("Papeo")`), `http.rs`; `cargo tree` sem `ureq`/`aws-lc` | não verificado (conta real) | não verificado (conta real) |
| R6 | `medir` (debug) conectou ao WhatsApp e mostrou o QR; sem vincular: 39 MB | — | parcial (sem conta vinculada) |
| R7, R8, R9, R11, R12 | mock no navegador (`pnpm dev`, Chromium sem janela, 48 conferências (49 depois da revisão, com o QR como `<img>` `data:`): lista, busca, conversa, anteriores, citação, envio com Enter/Shift+Enter, aviso, QR, código pelo número, "Usar o site", "Abrir como"), claro/escuro, 1280 e 390 px, teclado; capturas em `work/visual/wa/` | clippy cruzado | não verificado (conta real) |
| R10, R13, R14, R15 | `whatsapp.rs` (`handle`, `on_message`, `read`, `quick_reply`), `reply.rs`, `state.rs` (`can_reply`, contador); teste `whatsapp::tests` | clippy cruzado | não verificado (conta real) |
| R16 | testes `store::*` (teto, LID→número, não lidas, apagada/editada, gravação) | clippy cruzado | ok (teste) |
| R17 | `unlink`, `forget_remote`, `LoggedOut` (`stop_quiet` com `wipe`); pasta na da sessão | clippy cruzado | não verificado (conta real) |
| R18 | `ensure_reader` recusa bloqueado; `wa-message` só desbloqueado; aviso pelo `notify::deliver` (prévia escondida no bloqueio) | clippy cruzado | não verificado (app) |
| R19 | mock no navegador (Chromium sem janela, `work/visual/wa3/`): miniatura abre, PDF abre, "Salvar em Downloads" com aviso e "Mostrar na pasta", voz toca no leitor, figurinha aparece sozinha; `media` (teto, conferência depois do download, `safe_mime`); teste `whatsapp::tests::media_helpers`. Depois da 0.27.0: no app nativo a voz não tocava ("Este áudio não toca aqui."), porque a CSP não tinha `media-src` e caía em `default-src 'self'`, sem `data:`; corrigido com `media-src 'self' data: blob:` (prova no Chromium com a CSP do app: antes "erro 4", depois toca) | clippy cruzado; Ogg no WKWebView não verificado | não verificado (conta real) |
| R20 | mock: documento enviado pelo diálogo; foto leva o rascunho como legenda; `upload` (teto de 100 MB, `outgoing_kind`) | clippy cruzado | não verificado (conta real) |
| R21 | mock: seletor de reação, trocar e tirar a própria, responder com citação, Esc cancela; testes `store::*` (reação própria) | clippy cruzado | não verificado (conta real) |
| R22 | `refresh_groups` (ao conectar e grupo sem nome, no máximo a cada 5 min); figurinha no mock | clippy cruzado | não verificado (conta real) |
| R23 | testes `store::*` (apagada/editada; `only_the_author_edits_or_revokes`: contato e outro membro não editam nem apagam); mock (etapa 2) | clippy cruzado | ok (teste) |
| R24 | mock: fotos na lista e no cabeçalho, ícone sem foto; `avatar` (cache de 20 MB, 1 h sem foto, `image_mime`) | clippy cruzado | não verificado (conta real) |
| R25 | mock: botão de chamada abre o site ("Voltar ao leitor" na barra) | clippy cruzado | ok (mock) |
| R39 | conta real: foto recebida sem prévia (relato do Ygor, 2026-12-08); mock: foto com miniatura troca pela baixada, foto sem miniatura aparece pela baixada, em retrato, sem pular a conversa; teste `cache::tests` (guarda e tira as menos usadas) | clippy cruzado | não verificado (conta real depois da correção) |
| R26 | testes `store::tests::organize_chats` (arquivar desafixa; sem o sinal, mantém; mensagem nova tira do arquivo, salvo "manter arquivadas"; antiga fora de ordem não tira) e `history_sets_names_and_unread`; mock: arquivar, "Arquivadas" com o número, desarquivar | clippy cruzado | não verificado (conta real) |
| R27 | mock: fixada no topo na ordem, ícone, arquivada não fixa; recusa da 4ª (`PINS_MAX`) | clippy cruzado | não verificado (conta real) |
| R28 | mock: "Trancadas" com contador sem nome, abre pela autenticação do sistema e pelo PIN (errado recusa), fecha e tira a conversa aberta; trancar sem método pede PIN; `ensure_unlocked` nos comandos (foto inclusive), `close_locked` no `lock_app` (contador contra abrir no meio do bloqueio), prazo vencido no backend avisa a tela, aviso sem nome; teste `locked_survives_unknown_chats_and_merges` (trancada sem mensagem, LID→número, teto de conversas) | clippy cruzado | não verificado (conta real) |
| R29 | mock: marcar como não lida (ponto); teste `organize_chats` (conta uma, abrir tira a marca) | clippy cruzado | não verificado (conta real) |
| R30 | mock: silenciar por 8 h pelo submenu, ícone | clippy cruzado | não verificado (conta real) |
| R31 | mock: limpar e apagar com confirmação; teste `delete_clear_star_edit_revoke` (favoritas ficam) | clippy cruzado | não verificado (conta real) |
| R32 | mock: editar a enviada agora (campo com o texto, "editada"), antiga sem "Editar"; teste `delete_clear_star_edit_revoke` (só a própria, apagada não edita) | clippy cruzado | não verificado (conta real) |
| R33 | mock: apagar para todos e para mim, com confirmação; teste (só a própria) | clippy cruzado | não verificado (conta real) |
| R34 | mock: encaminhar para uma conversa, chega com "Encaminhada"; recebida encaminhada mostra o rótulo (`content::parse`) | clippy cruzado | não verificado (conta real) |
| R35 | mock: marca de favorita, filtro "Só as favoritas", favoritar | clippy cruzado | não verificado (conta real) |
| R36 | `wa_open` põe o nome em `current_chat`; `Snapshot.chat` com o site descarregado; o botão "Tarefas e anotações" da barra abre o painel | clippy cruzado | não verificado (app nativo) |
| R37 | mock: lembrete marcado, ícone; teste `remind_later_brings_the_chat_back` (volta não lida, desarquivada, no topo até ser lida, uma vez, sem mudar a hora da conversa) | clippy cruzado | não verificado (app nativo) |
| R38 | mock: número sem WhatsApp avisa; com WhatsApp abre a conversa; teste (conversa nova vazia sai, com mensagem fica) | clippy cruzado | não verificado (conta real) |
| R40 | `wa_media` `data` aceita vídeo até 16 MB; tela com `<video>` e "Salvar"; mock sem vídeo de exemplo (não exercitado); a mesma falta de `media-src` na CSP (ver R19) impedia o vídeo no app nativo, corrigida | clippy cruzado | não verificado (conta real) |
| R41 | teste `store::tests::receipts_polls_search_and_gallery` (só avança, só as minhas); `Event::Receipt` → `set_status`; mock: enviando → entregue → lida, tiques e rótulos | clippy cruzado | não verificado (conta real) |
| R42, R2 | `Event::ChatPresence`/`Presence` → `papeo://wa-presence`; `wa_typing` (no máximo a cada 8 s, "parou" em 6 s), `wa_active` (conversa aberta, janela à vista e em foco; indisponível ao bloquear e de novo ao reconectar), `watch_presence` ao abrir; mock: visto por último, digitando e parou | clippy cruzado | não verificado (conta real) |
| R43 | testes `content::tests::mentions_links_and_view_once` e da lista ("@Nome"); mock: "@Mãe" na mensagem, "@" sugere os participantes, Enter escolhe, a enviada sai com a menção | clippy cruzado | não verificado (conta real) |
| R44 | testes (opções sem repetidas, segredo fora da tela, votos do histórico por hash, trocar e tirar o voto); voto recebido aberto pela sessão (`open_vote`); mock: votar e trocar | clippy cruzado | não verificado (conta real) |
| R45 | teste `content::tests::location_contact_and_poll` (vCard com `waid`); mock: "Abrir no mapa" e "Conversar" | clippy cruzado | não verificado (conta real) |
| R46 | teste (mais novas primeiro, sem diferença de maiúsculas); mock: resultados, ir à mensagem, nada encontrado | clippy cruzado | não verificado (conta real) |
| R47 | `tests/pending-files.test.mjs`; mock no navegador: colar imagem e soltar arquivos caem na prévia, Enter envia, Esc esvazia; `wa_upload_bytes` (cabeçalho com teto que cabe a maior legenda, 100 MB) | clippy cruzado | não verificado (app nativo) |
| R48 | testes `ogg::*` (WebM do MediaRecorder com tamanho desconhecido → Ogg com CRC); mock com microfone falso: gravar, tempo, enviar e cancelar | clippy cruzado | não verificado (app nativo; WKWebView pode não gravar WebM, aí o botão some) |
| R49 | mock: recado, mídia e links guardados, bloquear com confirmação, participantes com administrador, sair do grupo; sem conexão, `partial` | clippy cruzado | não verificado (conta real) |
| R50 | testes (prévia de link, temporárias pela mensagem de protocolo e pelo prazo, visualização única sem conteúdo e sem mídia guardada); mock: prévia, aviso das temporárias, "abra no celular" | clippy cruzado | não verificado (conta real) |
| Etapa 5 na tela | mock (`wa-visual5`): 42 conferências sem erro no console, claro e escuro, 1280 e 420 px (cabeçalho, emoji e dados cabem); etapa 4 de novo: 44/44 | — | — |
| R51 | `wa_poll_create` (pergunta, 2 a 12 opções sem repetir); mock: repetidas avisadas, terceira opção aparece, enquete na conversa e voto que chega | clippy cruzado | não verificado (conta real) |
| R52 | testes `store::tests::group_read_by_everyone` (sem tamanho fica "enviada"; entregue e lida só com todos; recibo sem participante não conta; tamanho novo recalcula; resposta velha descartada; listas fora da tela) e `group_receipts_stay_small` (outro grupo não descarta a resposta; LID e número contam uma vez; só as 20 últimas; grupo grande esquece as listas) | clippy cruzado | não verificado (conta real) |
| R53 | mock: perfil abre, nome salvo, foto trocada (JPEG quadrado) e tirada; nome seguido de "indisponível" sem conversa à vista | clippy cruzado | não verificado (conta real) |
| R54 | teste `session::tests::invite_codes_and_people` (só pessoas, sem aparelho nem grupo); mock: grupo novo com contato e número, abre a conversa, avisa quem ficou de fora | clippy cruzado | não verificado (conta real) |
| R55 | mock: configurações só para administrador, nome e temporárias do grupo, temporárias na individual; sem administrador, nada editável | clippy cruzado | não verificado (conta real) |
| R56 | mock: tornar administrador, remover com confirmação, adicionar das conversas | clippy cruzado | não verificado (conta real) |
| R57 | teste do código do convite; mock: link, redefinir com confirmação, prévia e entrar, aviso de aprovação | clippy cruzado | não verificado (conta real) |
| R58 | mock: pedido listado e aprovado | clippy cruzado | não verificado (conta real) |
| R59 | `Event::GroupUpdate` → nome, prazo e tamanho guardados e `papeo://wa-group` (nunca de trancada fechada); mock: dados recarregam depois de promover e remover | clippy cruzado | não verificado (conta real) |
| Etapa 6 na tela | mock (`wa-visual6`): 33 conferências sem erro no console, claro a 1280 px e escuro no leitor separado a 420 px (dados do grupo e enquete cabem); etapas 4 (44/44) e 5 (42/42) de novo | — | — |
| R60 | testes `store::stories::tests::statuses_expire_revoke_and_persist` (24 h, repetido, só o autor apaga, não vistos primeiro, visto uma vez, volta do disco) e `lid_author_is_rekeyed_revoked_and_locked` (autor pelo LID passa ao número, trava por qualquer endereço, revogação acha); mock: lista sem o contato trancado, visualizador com setas, Espaço e Esc, foto carregada, avanço sozinho em 6 s | clippy cruzado | não verificado (conta real) |
| R61 | testes `audience::tests::except_never_reaches_the_excluded`, `modes_and_limits` e `blocked_never_receive` (excluído pelo LID ou pelo número, excluído sem LID recusa, bloqueado nunca recebe, só com, vazio, mais de 5000), `store::stories::tests::contacts_addresses_and_names` e `full_copy_of_contacts_drops_the_missing` (agenda que encolhe) e `whatsapp::social::tests::status_colors_and_files`; mock: público "Vai para 87 pessoas (Meus contatos)", texto publicado com cor, vídeo que não é MP4 recusado | clippy cruzado | não verificado (conta real) |
| R62 | teste de quem viu (LID e número = a mesma pessoa; só nos meus) e `for_ui` sem mensagem codificada nem destinatários; mock: quem viu, apagar com confirmação | clippy cruzado | não verificado (conta real) |
| R63 | teste `session::social::tests::channel_links_and_votes`; mock: verificado, silenciado, "12,8 mil seguidores", 30 publicações e mais 17 no topo, foto da publicação carregada | clippy cruzado | não verificado (conta real) |
| R64 | mock: voto marcado, trocado e tirado com a contagem; reação marcada e tirada | clippy cruzado | não verificado (conta real) |
| R65 | mock: silenciar marca a lista, deixar de seguir com confirmação tira da lista, link de canal já seguido avisa, link novo segue | clippy cruzado | não verificado (conta real) |
| R66 | mock: avisos primeiro, "Entrar" com aprovação avisa o pedido, "Entrar" abre a conversa na aba Conversas | clippy cruzado | não verificado (conta real) |
| Etapa 7 na tela | mock (`wa-visual7`): 49 conferências sem erro no console, claro a 1280 px e escuro no leitor separado a 420 px (abas, visualizador, novo status, canal em tela cheia com volta, comunidade); etapas 4 (44/44), 5 (42/42) e 6 (33/33) de novo no estado final | — | — |
| Etapa 4, janela | leitor separado a 420 px com seções e menu sem rolagem lateral; menu e seções no escuro | — | ok (mock) |
| Janela | leitor separado a 420 px (mínimo da janela) sem rolagem lateral com ações e seletor; escuro | — | ok (mock) |
