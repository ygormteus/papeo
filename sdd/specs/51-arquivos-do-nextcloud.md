# 51 — Arquivos do Nextcloud

- **Estado:** em andamento (aprovada por Ygor, 2026-12-07; etapa 1 implementada, conferência no navegador e no app nativo pendente)
- **Versão:** —
- **Relacionadas:** 05 (bloqueio), 06 e 21 (arquivos e anexos), 09 e 24
  (e-mail e anexos), 20 (idioma), 26 e 29 (Nextcloud Talk e o login),
  35, 36, 37 e 50 (planilhas, PDF e documentos)

## Problema

Quem usa o Nextcloud no Papeo só chega aos arquivos pela página web da
nuvem: pesada, fora do visual do Papeo e sem ligação com o resto do app.
Para editar uma planilha da nuvem no editor do Papeo é preciso baixar,
editar, salvar e enviar de volta à mão, com o risco de apagar a versão
que outra pessoa mudou no meio. No e-mail e no Talk, anexar algo que já
está na nuvem exige baixar e enviar de novo.

O cliente oficial do Nextcloud já sincroniza as pastas e tem arquivos sob
demanda no Windows e no Mac. O Papeo não deve competir com ele: deve
aproveitá-lo quando estiver instalado e falar direto com o servidor
quando não estiver.

## Fora do escopo

- Sincronizar pastas com o disco ou criar arquivos sob demanda no
  Explorer e no Finder (Cloud Files API no Windows, File Provider no Mac).
  Isso fica com o cliente oficial do Nextcloud (decisão de 2026-12-07:
  duplicar o motor de sincronização traria risco de perda de dados).
- Linux e servidores (VPS): o Papeo não roda neles. Lá, montar o
  Nextcloud com `rclone mount` ou `davfs2`, ou sincronizar com
  `nextcloudcmd`.
- Pastas e arquivos para usar sem rede. Sem rede, a lista mostra o erro
  (R31).
- Edição simultânea em tempo real (Collabora, OnlyOffice, Nextcloud
  Office): "Abrir no site" leva à página do arquivo.
- Versões, lixeira, etiquetas, comentários e atividade do Nextcloud:
  "Abrir no site".
- Pastas com criptografia de ponta a ponta do Nextcloud: aparecem, mas o
  conteúdo não abre (R30).
- Enviar uma pasta inteira de uma vez; baixar pasta como `.zip`.
- Compartilhar com usuários, grupos ou federação. Só link público (R25)
  e conversa do Talk (R24).
- Ler ou alterar o banco de sincronização do cliente oficial. O Papeo só
  lê a configuração dele, sem gravar nada (R9).

## Requisitos

### Conexão

- **R1.** A conta Nextcloud conectada pelo Login Flow v2 (spec 29, R2–R4)
  deve dar acesso aos arquivos com a mesma senha de app, sem um segundo
  login. Uma conta Nextcloud sem conexão deve mostrar, nos Arquivos,
  "Conectar ao Nextcloud", com o mesmo fluxo.
- **R2.** A conta Nextcloud deve ter a aba "Arquivos" ao lado do Talk. A
  tela Documentos deve ter "Abrir do Nextcloud", que mostra o mesmo
  navegador de arquivos como seletor (ver Perguntas, P1).
- **R3.** (alterado) Se o servidor recusar a senha de app (401) ou recusar
  só os arquivos (403, senha de app sem acesso aos arquivos), então o
  Papeo deve explicar o motivo e oferecer "Conectar de novo", que refaz o
  Login Flow v2 mantendo o modo da conta e revoga a senha anterior. Conta
  sem a senha neste computador (backup restaurado) aparece sem conexão.
  Limite: se a senha anterior já não está neste computador, ela não pode
  ser revogada daqui (fica nas configurações de segurança do Nextcloud).

### Navegar e abrir (etapa 1)

- **R4.** O navegador deve listar a pasta com nome, ícone do tipo (ou
  miniatura nas imagens), tamanho, data de modificação e marcas de
  favorito e compartilhado. Pastas vêm primeiro; a pessoa ordena por
  nome, data ou tamanho.
- **R5.** O navegador deve ter o caminho clicável (início > pasta >
  subpasta), voltar, atualizar e os atalhos "Favoritos" e "Compartilhados
  comigo". Ao reabrir a aba, volta à última pasta daquela conta enquanto
  o app estiver aberto.
- **R6.** A busca deve procurar pelo nome em todos os arquivos da conta,
  no servidor, e mostrar a pasta de cada resultado.
- **R7.** Quando a pessoa abrir um arquivo, o Papeo deve usar o leitor ou
  editor dele: PDF no leitor (spec 36), `.xlsx` no editor de planilhas
  (spec 35), `.docx` no editor de documentos (spec 50), e imagens e
  outros tipos na visualização (spec 21). O que nenhum deles abre oferece
  "Baixar" e "Abrir no app" (spec 06, R4).
- **R8.** "Baixar" deve gravar em Downloads com reserva exclusiva do nome
  (spec 06, R9) e marca de arquivo da internet (spec 06, R2). O download
  vai aos pedaços para um temporário e só no fim vai ao destino. Se não
  couber no disco, não deve começar.

### Cliente oficial do Nextcloud

- **R9.** Onde o cliente oficial do Nextcloud estiver configurado para o
  mesmo servidor e usuário, o Papeo deve ler (só ler) a configuração dele
  para saber quais pastas do servidor estão sincronizadas e em que pasta
  do computador.
- **R10.** (alterado) Quando a pessoa abrir um PDF, `.xlsx`, `.csv` ou
  `.docx` de uma pasta sincronizada pelo cliente oficial e o arquivo
  local tiver o mesmo tamanho e a mesma data de modificação do servidor
  (até 2 s de diferença), o Papeo deve abrir o arquivo local no leitor ou
  editor dele. Outros tipos nunca vão do arquivo local ao app do sistema
  por um clique (um `.exe` ou `.lnk` sincronizado rodaria): seguem pelo
  servidor, como em R7. Nos arquivos sob demanda, quem baixa o conteúdo
  e envia as alterações é o cliente oficial. Fora disso (arquivo ausente,
  diferente ou que não abre), deve usar o servidor (R7, R14).
- **R11.** Num arquivo de pasta sincronizada, o menu deve ter "Mostrar no
  Explorer" (Windows) ou "Mostrar no Finder" (Mac).

### Enviar e organizar (etapa 2)

- **R12.** A pessoa deve poder enviar arquivos para a pasta aberta pelo
  botão "Enviar arquivos" (um ou vários, um de cada vez, na ordem). Cada
  envio mostra o progresso e pode ser cancelado; um envio cancelado não
  deixa arquivo pela metade no servidor. Arrastar arquivos do computador
  para o navegador fica de fora: a janela da interface trata o soltar de
  arquivos pelo sistema, que não chega ao HTML sem desligar o arrastar
  interno (listas, abas) de todo o app.
- **R13.** Se já existir um arquivo com o mesmo nome, então o Papeo deve
  perguntar se substitui, mantém os dois (o novo ganha " (2)", " (3)"…)
  ou cancela. Nada é sobrescrito sem essa escolha: o envio novo usa
  `If-None-Match: *`, e a substituição usa `If-Match` com o ETag que a
  pessoa viu.
- **R14.** Arquivos até 100 MB devem ir num único pedido, lidos do disco
  aos pedaços, como no Talk (spec 29, R15). Os maiores devem ir pelo
  envio em partes do Nextcloud (partes de 10 MB), até o limite da P3.
- **R15.** A pessoa deve poder criar pasta, renomear, mover e copiar
  (escolhendo o destino no próprio navegador) e excluir. Mover, copiar e
  renomear nunca sobrescrevem o destino (`Overwrite: F`); se o nome
  existir, o Papeo avisa e deixa escolher outro nome ou outra pasta.
- **R16.** Excluir deve pedir confirmação e dizer que o item vai para a
  lixeira do Nextcloud, que pode ser restaurada pelo site.
- **R17.** Transferências que falham devem continuar na lista com o erro
  e o botão "Tentar de novo".

### Editar e salvar de volta (etapa 3)

- **R18.** "Editar no Papeo" num `.xlsx`, `.docx` ou PDF que veio do
  servidor deve baixar uma cópia de trabalho e abrir no editor. A janela
  mostra que o arquivo é do Nextcloud e em qual conta e pasta.
- **R19.** Salvar (Ctrl/⌘+S) deve enviar a cópia de trabalho ao servidor
  com `If-Match` e o ETag da versão aberta, e guardar o ETag novo.
  "Salvar como" oferece outro nome na nuvem ou um arquivo no computador.
- **R20.** Se o arquivo mudou no servidor desde que foi aberto (resposta
  412), então o Papeo não deve sobrescrevê-lo. Deve oferecer "Salvar como
  cópia" (com o nome "<nome> (cópia do Papeo AAAA-MM-DD HH-MM)") ou
  "Salvar no computador"; as alterações continuam abertas.
- **R21.** Se o envio falhar (sem rede, servidor fora), então a janela
  continua aberta com as alterações e oferece "Tentar de novo" e "Salvar
  no computador". Fechar com alterações não enviadas pede confirmação.
- **R22.** Um arquivo aberto pelo cliente oficial (R10) deve ser salvo no
  próprio arquivo local, como qualquer arquivo do disco. O cliente oficial
  envia a alteração.

### Anexar e compartilhar (etapa 4)

- **R23.** O editor de e-mail deve ter "Anexar do Nextcloud": a pessoa
  escolhe arquivos no navegador e decide entre anexar uma cópia (dentro
  dos limites de anexo do e-mail, spec 24) ou inserir um link público
  (R25) no texto.
- **R24.** O leitor do Talk deve ter "Compartilhar do Nextcloud", que
  compartilha um arquivo que já está na nuvem na conversa aberta, sem
  enviá-lo de novo. A conversa é a de quando a pessoa pediu (spec 29,
  R16).
- **R25.** A pessoa deve poder criar um link público de um arquivo ou
  pasta, com senha, data de validade e permissão (só ver, ou também
  enviar e editar) opcionais; copiar o link; e ver e apagar os links que
  já existem.
- **R26.** Se o servidor exigir senha ou validade nos links, então o
  Papeo deve pedi-las antes de criar o link, em vez de falhar.

### Segurança, privacidade e erros

- **R27.** O Papeo deve falar com o servidor só por `https:` e montar as
  URLs com cada parte do caminho codificada. Deve recusar caminhos com
  `..`, `.` sozinho, barra invertida ou caracteres de controle e não deve
  seguir redirecionamentos para outro endereço (vale também para o Talk:
  o cliente HTTP é o mesmo). Itens que o servidor responde como ausentes
  não entram na lista; pasta com mais de 5000 itens mostra os primeiros
  e avisa.
- **R28.** Enquanto o app estiver bloqueado (spec 05), os comandos de
  arquivos devem ser recusados e o navegador e as janelas não devem
  mostrar nada. Transferências já começadas terminam, sem mostrar o nome
  dos arquivos; desconectar ou remover a conta e "Esqueci o PIN" as
  cancelam.
- **R29.** As cópias de trabalho e os temporários devem ficar na pasta
  local do app, só para o usuário (0600 no Mac). Devem ser apagados ao
  fechar a janela (com o salvamento concluído ou descartado), ao
  desconectar ou remover a conta, em "Esqueci o PIN" e, ao abrir o app,
  as sobras. Nunca entram no backup nem na sincronização. Miniaturas
  ficam só na memória, com teto.
- **R30.** Se o arquivo estiver numa pasta com criptografia de ponta a
  ponta ou o servidor recusar o conteúdo, então o Papeo deve explicar o
  motivo e oferecer "Abrir no site".
- **R31.** Sem rede, o navegador deve mostrar o erro com "Tentar de
  novo", sem apagar a lista que já estava na tela.
- **R32.** Menus, botões e mensagens devem seguir o idioma do app
  (spec 20).
- **R33.** O registro do app (log e diagnóstico, spec 48) não deve
  conter nomes nem caminhos de arquivo, links públicos nem senhas.

## Perguntas

Todas as propostas aprovadas por Ygor em 2026-12-07.


- [x] **P1. Onde fica.** Proposta: aba "Arquivos" na conta Nextcloud, mais
  "Abrir do Nextcloud" na tela Documentos e os seletores do e-mail e do
  Talk (R2, R23, R24). Alternativa: só a aba. (Ygor)
- [x] **P2. Conta aberta pelo site.** Hoje a conexão do Login Flow v2 nasce
  no leitor do Talk. Proposta: conectar os arquivos também numa conta
  Nextcloud que abre o Talk pelo site, sem obrigar a trocar para o
  leitor. Isso muda o papel de `Service.talk` de "conta do Talk" para
  "conta Nextcloud conectada"; o nome do campo no `services.json` fica,
  para os arquivos antigos lerem igual. (Ygor)
- [x] **P3. Limites.** Proposta: download sem teto de tamanho, só começa se
  sobrar pelo menos 1 GB livre depois dele; envio até 10 GB por arquivo.
  (Ygor)
- [x] **P4. Configuração do cliente oficial.** Proposta: ler o
  `nextcloud.cfg` em `%APPDATA%\Nextcloud\` (Windows) e em
  `~/Library/Preferences/Nextcloud/` (Mac), contas e pastas
  (`localPath`, `targetPath`). **A confirmar:** o formato atual e onde
  ficam as pastas do File Provider no Mac (`~/Library/CloudStorage/`).
  Sem achar a configuração, R9–R11 simplesmente não valem e tudo vai pelo
  servidor. (implementação, conferir no cliente atual)
- [x] **P5. Ordem de entrega.** Proposta: uma versão por etapa (1 → 4),
  cada uma com a verificação dela. (Ygor)

## Design

Etapas 1 e 2 implementadas como abaixo (consulta de impacto com RepoWise
e Graphify em 2026-12-07). Os itens das etapas 3 e 4 continuam rascunho.

**Etapa 1, como ficou:**

- `papeo-core/src/cloud_files.rs`: `clean_path`, `path_from_href`,
  corpos de `PROPFIND`/`REPORT`/`SEARCH`, `parse_multistatus` (só
  `propstat` 200; até 5000 itens), `parse_shared`, `http_date`,
  `parse_client_cfg`/`folders_for`/`local_path` (a pasta mais específica
  ganha; no Windows, nome inválido = sem arquivo local), `same_version`,
  `inside` e `fits` (margem de 1 GB).
- `src-tauri/src/cloud.rs`: comandos `cloud_accounts`, `cloud_login`,
  `cloud_login_cancel`, `cloud_logout`, `cloud_list`, `cloud_favorites`,
  `cloud_shared`, `cloud_search`, `cloud_thumb` (reusa
  `talk::preview`), `cloud_open`, `cloud_download`, `cloud_reveal`, nas
  capabilities `default` e `docs` (nunca `services`). Abrir pelo servidor
  reusa `talk::file` (visualização da spec 21, teto de 200 MB); baixar
  não tem teto e para se sobraria menos de 1 GB livre no disco do
  temporário ou no de Downloads (o menor; sem a medida do disco, não
  checa) e recusa pasta e arquivo cifrado de ponta a ponta. Do cliente
  oficial só abrem PDF, `.xlsx`, `.csv` e `.docx`, pelo caminho resolvido
  e conferido dentro da pasta sincronizada.
- Revisão crítica independente (2026-12-07): 1 alto, 3 médios e 9 baixos,
  todos corrigidos — abrir tipo qualquer do arquivo local pelo app do
  sistema; margem medida só no temporário; sem reconexão (`cloud_login`
  agora reconecta e revoga a senha anterior; `cloud_accounts` confere o
  cofre); redirecionamento para outro endereço (`Policy::custom` de mesma
  origem em `talk::http`); desconectar/conectar só os arquivos mexendo na
  janela separada e na tela de conectar do leitor; busca agendada por
  cima da aba; cache de miniaturas sem teto e guardando falhas; baixar
  arquivo cifrado; abrir o caminho não resolvido; item 404 na lista e
  pasta cortada sem aviso; erro de rede com a URL (`without_url`); ano
  gigante na data.
- P2: `TalkAccount.site` (`serde(default)`, omitido quando falso).
  `Service::talk_reader` decide leitor, vigia, "Responder" e o status;
  `talk::login(…, site)`; `cloud_login` conecta com `site = true`;
  "Abrir no leitor" (`webviews::show_site(false)`) zera `site`;
  desconectar uma conta `site` não a leva ao leitor.
- Interface: `src/lib/files/CloudBrowser.svelte` (abas Pastas, Favoritos e
  Compartilhados comigo, busca com espera de 350 ms, caminho clicável,
  ordenação, miniaturas só ao aparecer, última pasta por conta na
  memória). No leitor do Talk, botão de pasta na barra das conversas;
  em Documentos, cartão "Abrir do Nextcloud" com o seletor de conta e
  "Conectar ao Nextcloud". "Abrir no site" e "Mostrar na pasta" só onde a
  capability permite (leitor do Talk).

**Etapa 2, como ficou:**

- Comandos `cloud_pick` (diálogo do sistema aberto pelo backend, como
  em Documentos: a camada `docs` não ganha `dialog:allow-open`),
  `cloud_upload`, `cloud_transfer_cancel`, `cloud_mkdir`, `cloud_move`
  (renomear, mover e, com `copy`, copiar: `cloud_copy` do rascunho virou
  esse parâmetro) e `cloud_delete`, nas capabilities `default` e `docs`.
- `cloud_upload(id, transfer, folder, path, conflict, etag)`: `conflict`
  é `ask` (devolve `exists` com o nome e o ETag atual), `replace` (exige
  o ETag visto; `If-Match`) ou `keep` (" (2)"… até 99). Até 100 MB, um
  `PUT` com `If-None-Match: *` e o arquivo lido aos pedaços
  (`talk::file_chunks`); acima, `MKCOL` em `/remote.php/dav/uploads/`,
  partes de 10 MB (`00001`…) e `MOVE .file` com `Overwrite: F` (ou `T`
  ao substituir), conferindo antes se o destino existe ou mudou, já que
  o `MOVE` não aceita condição. Falha ou cancelamento apaga a pasta de
  envio. Progresso no evento `papeo://cloud-transfer` a cada 200 ms.
- Registro `cloud::Transfers` (`Mutex` próprio, nunca junto do estado):
  id do envio → conta e sinal de cancelar. O bloqueio não cancela (R28);
  `talk::logout`, `remove_service` e `lock::forget_pin` cancelam.
- Interface no `CloudBrowser`: "Enviar arquivos" e "Nova pasta" na pasta
  aberta; menu "Mais ações" na linha (Renomear, Mover para…, Copiar
  para…, Excluir; fora de "Compartilhados comigo" e de pasta cifrada);
  mover/copiar escolhendo a pasta no próprio navegador ("Mover para cá");
  pergunta de conflito (Substituir / Manter os dois; Esc pula o
  arquivo); lista de envios com progresso, "Cancelar", erro e "Tentar de
  novo".

**Rascunho original:**

- **Módulos:**
  - `papeo-core/src/cloud_files.rs` (novo): leitura das respostas
    WebDAV (`PROPFIND`, `SEARCH`) com o `quick-xml` que o `papeo-office`
    já usa; conferência de caminho e nome (R27); nome de "manter os
    dois" e de cópia em conflito (R13, R20); leitura do `nextcloud.cfg`
    e correspondência entre caminho do servidor e local (R9, R10); a
    decisão "local ou servidor" pelo tamanho e pela data.
  - `papeo-core/src/talk.rs`: `TalkAccount` (`server`, `user`, `uid`)
    passa a servir aos arquivos; o `uid` já é o da WebDAV.
  - `src-tauri/src/cloud_files.rs` (novo): comandos, transferências,
    envio em partes, cópias de trabalho. Reaproveita do
    `src-tauri/src/talk.rs` o cliente `https_only`, a montagem de `url`,
    a leitura aos pedaços até o teto e o envio do disco com
    `Content-Length`.
  - Editores (`Sheet.svelte`, `Writer.svelte`, `Pdf.svelte` e os
    comandos de salvar deles): um destino de salvamento "Nextcloud"
    (`service` + caminho + ETag) além do caminho local.
  - `src/lib/files/` (novo): navegador e seletor; `TalkReader.svelte`
    ganha a aba e "Compartilhar do Nextcloud"; `MailComposer.svelte`,
    "Anexar do Nextcloud"; `Documents.svelte`, "Abrir do Nextcloud".
- **Dados persistidos:** nada novo no `services.json` além da P2.
  `recent-docs.json` ganha entradas opcionais de arquivo da nuvem
  (`service`, caminho do servidor), lidas como hoje quando ausentes. Ver
  com a consulta de impacto se cabe no formato atual ou pede `version`.
  Cópias de trabalho em `app_local_data_dir/cloud-work/` (R29), fora do
  backup e da sincronização.
- **Comandos e permissões:** na capability `default`, nunca na
  `services` (sites remotos não chegam aos arquivos). Nomes provisórios:
  `cloud_list`, `cloud_search`, `cloud_thumb`, `cloud_download`,
  `cloud_open`, `cloud_upload`, `cloud_transfer_cancel`, `cloud_mkdir`,
  `cloud_move`, `cloud_copy`, `cloud_delete`, `cloud_save`,
  `cloud_reveal`, `cloud_share_create`, `cloud_share_list`,
  `cloud_share_delete`, `cloud_share_room`. Entram em `COMMANDS`
  (`build.rs`), `api.ts` e `devMock.ts`. Evento
  `papeo://cloud-transfer` para o progresso.
- **Servidor:** WebDAV em `/remote.php/dav/files/<uid>/…`; envio em
  partes em `/remote.php/dav/uploads/<uid>/<id>/` com `MOVE` final;
  links e Talk pela OCS `files_sharing/api/v1/shares` (tipo 3, link;
  tipo 10, conversa); miniaturas em `/index.php/core/preview`.
- **Concorrência:** HTTP assíncrono fora da thread principal; nunca
  segurar `AppState::lock()` durante rede ou disco. Fila de transferências
  com lock próprio e geração por conta, como o vigia do Talk: desconectar
  cancela e nada é gravado depois.
- **Segurança e privacidade:** R27–R30 e R33. Senha de app só no
  `Authorization` para o próprio servidor. A configuração do cliente
  oficial é lida só no backend, nunca gravada; o caminho local que sai
  dela é conferido (absoluto, existente, dentro da pasta sincronizada)
  antes de abrir. "Esqueci o PIN" apaga `cloud-work/` (`lock::wipes`).
- **Plataformas:** iguais, menos R9–R11: arquivo e chaves do
  `nextcloud.cfg`, pastas do File Provider no Mac e o texto de "Mostrar
  no Explorer/Finder".
- **Arquitetura:** atualizar `sdd/arquitetura.md` (§4 componentes, §6
  `cloud-work/` e `recent-docs.json`, §7 comandos, integrações externas,
  §9, §10 e §12) no mesmo commit de cada etapa.

## Tarefas

1. [x] Responder P1–P5; consulta de impacto (RepoWise e Graphify) sobre
   `talk.rs`, `state.rs`, `build.rs`, capabilities, `api.ts`,
   `devMock.ts` e `docs.rs`; fechar o Design.
2. [x] Núcleo: WebDAV, caminhos, nomes de conflito e configuração do
   cliente oficial (R4, R6, R9, R10, R13, R20, R27) — testes de unidade
   com respostas e `nextcloud.cfg` fictícios. (Nomes de conflito, R13 e
   R20, ficam para as etapas 2 e 3.)
3. [x] Etapa 1: conexão, navegador, busca, abrir, baixar, cliente oficial
   (R1–R11, R28–R33) — testes do backend com servidor local falso;
   `devMock` e conferência no navegador.
4. [x] Etapa 2: enviar, partes, organizar, transferências (R12–R17) —
   testes de envio (`If-None-Match`, `If-Match`, `Overwrite: F`,
   cancelar).
5. [ ] Etapa 3: cópia de trabalho e salvar de volta (R18–R22) — teste do
   412 sem sobrescrever; limpeza das cópias.
6. [ ] Etapa 4: anexar no e-mail, compartilhar no Talk, links públicos
   (R23–R26).
7. [ ] Revisão crítica independente (rede, caminhos, credencial,
   sobrescrita) e atualização do `arquitetura.md`.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R4, R6, R27 | testes `cloud_listing_stops_just_past_the_limit`, `cloud_propfind_listing_is_read`, `cloud_href_is_relative_to_the_user_folder`, `cloud_clean_path_refuses_escapes`, `cloud_search_body_escapes_and_drops_wildcards`, `cloud_shared_with_me_is_read`, `cloud_http_date_is_unix_seconds` (`cargo test -p papeo-core cloud`) | não verificado | ok (teste) |
| R9, R10 | testes `cloud_client_cfg_is_read`, `cloud_local_path_needs_a_covering_folder`, `cloud_same_version_by_size_and_date`; `nextcloud.cfg` real não conferido (P4) | não verificado | não verificado |
| R8 (P3) | teste `cloud_download_keeps_a_free_margin` | não verificado no app | não verificado no app |
| R1, R2 (P2) | testes `files_only_connection_keeps_the_talk_on_the_site`, `talk_account_only_on_nextcloud` | não verificado (servidor real) | não verificado (servidor real) |
| R2, R4–R8, R11, R30–R32 (interface) | navegador com `devMock` (2026-12-07): aba Arquivos no leitor e Documentos > Abrir do Nextcloud com conectar; pastas, caminho, ordenação, busca (resultado com a pasta), Favoritos, Compartilhados comigo, miniaturas, pasta cifrada (aviso + Abrir no site), baixar e `.txt` (aviso de Downloads), troca de aba durante a busca, Tab com foco visível e Enter abrindo pasta; claro e escuro, 1280 e 700 px, sem estouro nem erro de console; capturas em `work/visual/51/` | não verificado (app nativo) | não verificado (app nativo) |
| R28, R29, R33 | código e revisão independente | não verificado | não verificado |
| R12–R15 (servidor) | testes `cloud_upload_never_overwrites_without_asking`, `cloud_upload_keeps_both_or_replaces_the_seen_version`, `cloud_upload_cancelled_sends_no_whole_file`, `cloud_upload_in_parts_moves_without_overwriting`, `cloud_move_and_mkdir_never_overwrite` (servidor local falso; `cargo test -p papeo --lib cloud_`) | não verificado (servidor real) | ok (teste) |
| R12, R13, R15–R17 (interface) | navegador com `devMock` (2026-12-07): enviar dois arquivos (fila, progresso), conflito com "Manter os dois" → "Plano 2027 (2).xlsx", nova pasta, renomear para nome existente (erro e outro nome), mover escolhendo a pasta, excluir com confirmação | não verificado (app nativo) | não verificado (app nativo) |
| R18–R26 | etapas 3 e 4 | — | — |
