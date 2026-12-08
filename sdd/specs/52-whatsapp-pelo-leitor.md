# 52 — WhatsApp pelo leitor do Papeo

- **Estado:** em andamento (etapa 1)
- **Versão:** —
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
- Status (stories), comunidades, canais, enquetes (aparecem como texto),
  criar e administrar grupos, editar e apagar mensagens para todos.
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
  manual): assim o celular continua recebendo as notificações.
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
  de novo.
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
  `chats.json` + `msgs/<hash>.json` (conversas e mensagens do Papeo). Fora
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
  nunca pego junto com o do estado.
- **Segurança e privacidade:** as chaves ficam em SQLite sem cifra na
  pasta do app (o mesmo nível do IndexedDB do WhatsApp Web na webview).
  Nada de conteúdo em log nem no diagnóstico. A chave de conversa
  (`jid`) é conferida antes de virar nome de arquivo (hash) ou alvo de
  envio. Mídia só de `https://` dos servidores do WhatsApp, sem
  redirecionamento, com teto de bytes. Mensagens são texto (nunca HTML);
  links abrem no navegador.
- **Plataformas:** iguais; a biblioteca não é testada oficialmente em
  Windows e macOS (só Linux), então a conferência no app nativo nas duas é
  obrigatória antes de sair da fase experimental.

## Tarefas

1. [x] Etapa 1: crate `papeo-whatsapp` (sessão, HTTP, conteúdo, eventos,
   QR), testes do conteúdo e do QR, exemplo `medir` (R1–R6).
2. [x] Etapa 2: conta no leitor, vincular, lista, conversa, texto, avisos,
   contador, resposta rápida, desvincular e remoção (R7–R18).
3. [ ] Etapa 3: mídia, envio de arquivo, citação, reações, grupos,
   apagadas/editadas, fotos (R19–R25).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R4, R5 | testes `content::*`, `event::*`, `qr::*`, `session::*` (13) | clippy cruzado ok | ok (teste) |
| R2, R3 | `session.rs` (presença manual, `with_os("Papeo")`), `http.rs`; `cargo tree` sem `ureq`/`aws-lc` | não verificado (conta real) | não verificado (conta real) |
| R6 | `medir` (debug) conectou ao WhatsApp e mostrou o QR; sem vincular: 39 MB | — | parcial (sem conta vinculada) |
| R7, R8, R9, R11, R12 | mock no navegador (`pnpm dev`, Chromium sem janela, 48 conferências: lista, busca, conversa, anteriores, citação, envio com Enter/Shift+Enter, aviso, QR, código pelo número, "Usar o site", "Abrir como"), claro/escuro, 1280 e 390 px, teclado; capturas em `work/visual/wa/` | clippy cruzado | não verificado (conta real) |
| R10, R13, R14, R15 | `whatsapp.rs` (`handle`, `on_message`, `read`, `quick_reply`), `reply.rs`, `state.rs` (`can_reply`, contador); teste `whatsapp::tests` | clippy cruzado | não verificado (conta real) |
| R16 | testes `store::*` (teto, LID→número, não lidas, apagada/editada, gravação) | clippy cruzado | ok (teste) |
| R17 | `unlink`, `forget_remote`, `LoggedOut` (`stop_quiet` com `wipe`); pasta na da sessão | clippy cruzado | não verificado (conta real) |
| R18 | `ensure_reader` recusa bloqueado; `wa-message` só desbloqueado; aviso pelo `notify::deliver` (prévia escondida no bloqueio) | clippy cruzado | não verificado (app) |
| R19–R25 | não verificado | — | — |
