# Papeo — Documento de Design de Software

- **Versão do app descrita:** 0.13.0
- **Público:** quem vai mudar o código do Papeo
- **Atualizar quando:** mudar um contrato da §12, um arquivo persistido
  (§6), um comando ou capability (§7) ou uma decisão (§13)

## 1. Propósito e escopo

O Papeo é uma suíte leve de comunicação e trabalho no macOS e no Windows.
Ele junta mensageiros e e-mail (WhatsApp, Telegram, Discord, Gmail,
Outlook, webmail, qualquer site) numa janela só. Cada conta é o próprio
site, aberto numa webview do sistema com sessão isolada. Em volta disso o
app acrescenta notificações nativas, não perturbe, bloqueio, tarefas
ligadas a conversas, resposta rápida, leitor de e-mail por IMAP e economia
de memória.

A partir da spec 35, o Papeo também edita documentos localmente,
começando pelas planilhas (`.xlsx` e `.csv`). O motor é próprio, em Rust,
e preserva o que não foi editado. Documentos de texto (`.docx`) seguem a
spec 50, com o mesmo princípio; por enquanto só a leitura no crate.

Este documento descreve **como o Papeo é construído hoje**. O
comportamento esperado de cada recurso fica nas especificações de
[`specs/`](specs/README.md).

### Objetivos

1. **Leveza:** usar a webview do sistema (WKWebView, WebView2) em vez de um
   Chromium embutido. O próprio app fica em ~50 MB; o peso real é o dos
   sites (WhatsApp Web: 1–2 GB por conta).
2. **Contas separadas:** várias contas do mesmo serviço, cada uma com seu
   login.
3. **Privacidade local:** nada sai do computador sem uma ação explícita
   (sincronização opcional, cifrada de ponta a ponta).
4. **Sites intocados:** o Papeo observa e conversa com o site por um script
   pequeno, sem alterar o funcionamento do site.
5. **Documentos leves:** editar arquivos de escritório sem instalar outro
   programa nem enviar o arquivo a um site, com motor próprio em Rust,
   carregado só quando um documento está aberto.

### Fora do escopo

- Linux (o código compila partes, mas não há build nem suporte).
- APIs oficiais dos mensageiros. O Papeo não usa a API do WhatsApp nem a do
  Telegram: tudo passa pelo site.
- Servidor próprio. Não existe backend do Papeo; as únicas redes são os
  sites, os servidores de e-mail, o Google Drive (sincronização) e o
  GitHub (atualizações).

## 2. Visão geral

```mermaid
flowchart LR
  subgraph Janela main
    UI["webview ui<br/>(Svelte 5)"]
    S1["webview svc-…<br/>WhatsApp"]
    S2["webview svc-…<br/>Gmail"]
  end
  POP["janela popover<br/>(mini janela)"]
  PRE["janela preview<br/>(links)"]
  ATT["janela attachment<br/>(anexos)"]

  subgraph Backend Rust
    CMD["commands.rs<br/>84 comandos"]
    ST["state.rs<br/>AppState + publish"]
    WV["webviews.rs"]
    NT["notify.rs<br/>notifications.rs"]
    BG["spawn_maintenance<br/>(15 s)"]
    ML["mail.rs / mailbox.rs<br/>IMAP + SMTP"]
    SY["sync.rs / drive.rs"]
    UP["updater.rs"]
  end
  CORE[("papeo-core<br/>modelo, regras, IMAP,<br/>arquivos")]

  UI -- invoke --> CMD
  POP -- invoke --> CMD
  S1 -- "service_notify<br/>service_status" --> NT
  S2 -- "service_notify<br/>service_status" --> NT
  ST -- "papeo://state" --> UI
  ST -- "papeo://state" --> POP
  CMD --> ST
  CMD --> WV
  WV --> S1
  WV --> S2
  BG --> ST
  ML --> CORE
  SY --> CORE
  ST --> CORE
  UP -.-> GH[(GitHub Releases)]
  ML -.-> IMAP[(Servidores IMAP/SMTP)]
  SY -.-> GD[(Google Drive appData)]
```

Camadas:

| Camada | Onde | Papel |
|---|---|---|
| Interface | `src/` (Svelte 5 + Vite) | Telas, diálogos, atalhos. Não guarda estado de verdade: recebe o `Snapshot` do backend e chama comandos. |
| App nativo | `src-tauri/src/` (Tauri 2, `unstable` para multiwebview) | Janelas e webviews, ACL de comandos, notificações, bandeja, bloqueio, rede (IMAP, SMTP, OAuth, Drive), laços de fundo. |
| Núcleo | `crates/papeo-core/` (Rust puro, sem Tauri) | Modelo de dados, validação, formatos em disco, regras puras, cliente IMAP, criptografia da sincronização. Testável em qualquer máquina. |
| Documentos | `crates/papeo-office/` (Rust puro, sem Tauri) | Planilhas (spec 35): leitura e gravação de `.xlsx` sem perdas; depois fórmulas, formatos e CSV. Testável em qualquer máquina. |
| PDF | `crates/papeo-pdf/` (Rust puro, sem Tauri) | Leitor de PDF (spec 36): desenho pelo `hayro`; extração de texto, busca sem acento e sem caixa, ordem bidi, sumário e links nossos; tetos de bytes, pixels e glifos. Edição (spec 37, módulo `edit`): lista de operações gravada por atualização incremental com o `lopdf` 0.47 (só sobre PDF que o `hayro` já abriu; resultado reaberto pelo `hayro`); fontes OFL embutidas em `fonts/` (Noto Sans para texto fora do WinAnsi, Dancing Script para a assinatura digitada), gravadas em subconjunto Type0/`Identity-H` com `/ToUnicode` (`skrifa` + `subsetter`); troca de texto (`edit::retext`) com leitor de fluxo de conteúdo próprio, que reescreve no lugar só os operadores do trecho. Testável em qualquer máquina. |

Mais dois scripts injetados em toda webview de serviço:
`notification_shim.js` (ponte com o site) e `voice_enhance.js` (limpeza de
voz do WhatsApp).

## 3. Restrições

- **Plataformas:** macOS 14+ (por causa do `data_store_identifier` do
  WKWebView) e Windows 10/11 com WebView2.
- **Multiwebview do Tauri é instável:** depende de `features = ["unstable"]`.
  As webviews dos serviços são filhas da janela `main` e ficam **por cima**
  do HTML da interface; por isso existe o mecanismo de área e sobreposição
  (§8.2).
- **Thread principal:** `Window::add_child`, `is_focused`, `with_webview` e
  os métodos de bandeja/menu despacham para a thread principal e esperam.
  Daí as regras de concorrência da §9.
- **Sem conta Apple Developer:** o macOS usa um certificado autoassinado
  estável (sem notarização). O Windows ainda sai sem assinatura.
- **Desenvolvimento no Mac:** não há alvo Windows local. O Windows é
  conferido pelo clippy no CI (`clippy-windows.yml`) e pelo Autoteste.

## 4. Componentes do app nativo (`src-tauri/src`)

| Módulo | Responsabilidade |
|---|---|
| `lib.rs` | Plugins, `setup` (carrega arquivos, cria `AppState`, janela `main`, inicia os subsistemas), registro dos comandos, `spawn_maintenance`, detecção de repouso |
| `state.rs` | `AppState` (`Mutex<Inner>`), gravação em disco fora do lock (`DiskWriter`), `Snapshot`, `publish` com `rev` |
| `webviews.rs` | Criar, posicionar, ativar, hibernar, recarregar e reabrir webviews de serviço; scripts injetados; permissões de mídia; downloads e novas janelas |
| `commands.rs` | Comandos chamados pela interface (validação, depois `state`/`webviews`) |
| `notify.rs` | Comandos dos sites (`service_notify`, `service_status`), limite de frequência, foco depois de notificação |
| `notifications.rs` | Notificação nativa: `UNUserNotificationCenter` no macOS e toast WinRT no Windows, com Responder, Lembrar em 1 h, Adiar, Concluir |
| `reply.rs` | Resposta rápida: carrega a conta, confere o site e pede ao shim para enviar |
| `popover.rs` | Mini janela da barra de menus ou da bandeja |
| `detach.rs` | Conta em janela separada (spec 32): janela `win-<id>-<n>`, a webview do site passa para ela (`reparent`) e volta ao fechar; o leitor ganha a webview local `rd-<id>` (`DetachedReader.svelte`), que também recebe `papeo://state` |
| `compose_window.rs` | Editor de e-mail em janela própria (spec 38): janela `mc-<n>` com a interface montando só o editor (`ComposeWindow.svelte`); o conteúdo inicial fica num mapa com lock próprio até `mail_compose_start`; some no bloqueio, fecha ao apagar dados e ao restaurar backup |
| `mail_view.rs` | Mensagem de e-mail em janela própria (spec 55): janela `mv-<n>` com a interface montando só a mensagem (`MailWindow.svelte`); a mensagem já lida pelo leitor fica num mapa com lock próprio até `mail_view_start`, só na memória; `mail_view_print` imprime a janela (macOS); some no bloqueio (`sync_lock`) e fecha ao apagar os dados ou restaurar um backup |
| `tray.rs`, `menu.rs` | Ícone e menu da bandeja; menu nativo (só macOS) |
| `downloads.rs`, `attachment.rs`, `preview.rs` | Downloads, visualização de anexos dos sites e do leitor de e-mail (Quick Look ou webview; spec 21), prévia de links |
| `lock.rs` | Bloqueio com Touch ID/Windows Hello ou PIN do Papeo |
| `sessions.rs` | Pastas de sessão; remoção adiada com novas tentativas |
| `memory.rs`, `memory/webview2.rs`, `idle.rs` | Memória por conta (footprint no macOS, memória residente dos processos do ambiente WebView2 no Windows, árvore por compatibilidade), tempo ocioso e tela apagada |
| `mail.rs` | Vigia IMAP por conta (IDLE, avisos, contador, site hibernado) |
| `mailbox.rs` | Leitor de e-mail (conexão de leitura por conta) e envio por SMTP (lettre) |
| `silence.rs` | Saída do não perturbe/horário silencioso: resumo e notificação (spec 17) |
| `lang.rs` | Idioma (spec 20): escolha + idioma do sistema (`sys-locale`), script `__PAPEO_LANG` das janelas auxiliares |
| `address_book.rs` | Endereços conhecidos do leitor de e-mail (spec 25): lock próprio, `mail-contacts.json` gravado a cada 15 s se mudou |
| `mail_rules.rs` | Regras para e-mails novos (spec 71): `tick` no laço de manutenção, uma rodada por vez em thread própria, com a conexão de leitura só se livre; `mail-rules.json` com lock próprio, nunca junto do `AppState` |
| `mail_folders.rs` | Criar, renomear, excluir e esvaziar pastas (spec 73): confere a conta antes e depois, faz regras, favorita e central acompanharem o nome novo e tira as cópias locais |
| `auto_backup.rs` | Backup automático (spec 76): `tick` no laço de manutenção, gravação em thread própria; `auto-backup.json` com lock próprio; desligado por "Esqueci o PIN" |
| `outbox.rs` | Envios de e-mail em espera para desfazer (spec 16): fila na memória e em `outbox/` |
| `cloud_work.rs` | Editar no Papeo um arquivo do Nextcloud (spec 51, etapa 3): `cloud_edit` baixa a cópia de trabalho em `cloud-work/` e abre no editor; cada gravação do editor nela (`saved`, chamado por `sheets`, `writer` e `pdf`) vai ao servidor com `If-Match`; 412 vira "Salvar como cópia"; registro `Works` com lock próprio; fechar ou sair do app com envio pendente, falho ou em conflito pergunta (`papeo://cloud-unsent`; "Voltar" chama `cloud_work_stay`); "Salvar como" no computador desliga a cópia (`moved`) |
| `cloud_share.rs` | Anexar e compartilhar arquivos do Nextcloud (spec 51, etapa 4): links públicos pela OCS `files_sharing` (tipo 3; regras do servidor em `cloud/capabilities`), compartilhar na conversa do Talk (tipo 10) e cópia em base64 para anexar ao e-mail |
| `cloud.rs` | Arquivos do Nextcloud (spec 51): comandos `cloud_*` pela WebDAV e OCS com a senha de app do Talk (`talk::creds`), download para Downloads sem teto de tamanho (para se sobraria menos de 1 GB livre), arquivo local do cliente oficial do Nextcloud quando é a mesma versão (lê só o `nextcloud.cfg`). Respostas lidas em `papeo_core::cloud_files`. Nada de nome ou caminho de arquivo no log |
| `microsoft.rs`, `drive.rs` | OAuth de app de computador (PKCE, loopback): Microsoft (IMAP/SMTP) e Google (Drive) |
| `secrets.rs` | Senhas IMAP: arquivo 0600 (macOS) ou Gerenciador de Credenciais (Windows); `read_checked` separa "não existe" de "não deu para ler" |
| `vault_key.rs` | Chave aleatória de 32 bytes no cofre para cifrar arquivos locais (e-mails guardados sem rede, spec 42; fila agendada, spec 41; envios em espera, spec 16): só cria a chave quando o cofre diz que ela não existe; erro do cofre não troca a chave nem apaga nada |
| `sync.rs`, `organizer.rs` | Sincronização das tarefas pelo Drive; tarefas, lembretes e anotações |
| `updater.rs` | Consulta e instalação de versões (`tauri-plugin-updater`). Instalação por clique ou sozinha (spec 10, R8–R16): `tick` mede o momento (`facts` → `papeo_core::update::auto_ready`: versão vista há um dia (`update-seen`), computador parado, sem outro programa em tela cheia no Windows, nada por salvar ou enviar no Papeo nem no campo em foco de um site, sem chamada, sem download) e `auto_install` baixa, confere de novo e instala; marca `update-hidden` para reabrir escondido |
| `diag.rs` | Copiar diagnóstico (spec 48): erros recentes só na memória (área, código fixo e horário; 30 no máximo, recomeça ao abrir), resultado da última consulta de atualização, `diagnostic_report` (copia campos do estado sob o lock, solta antes de medir memória, tema e versão do WebView; monta e varre em `papeo_core::diagnostic`) e `diagnostic_save` (varre de novo e grava `.txt` escolhido no diálogo). Pontos de registro: `updater.rs`, `mail.rs`, `talk.rs`, `pdf.rs`, `sync.rs`. Mutex próprio, nunca junto de outro lock |
| `webcrypto.rs` | Chave mestra do WebCrypto do WebKit em arquivo (macOS 15+), sem pedir senha a cada versão |
| `docs.rs` | Documentos recentes (spec 35 R30, R31): `recent-docs.json`, comandos `docs_*`, evento `papeo://docs`; camada `docs-<n>` sobre a área de conteúdo na tela Documentos, com o soltar de arquivos nativo (posicionada por `apply_layout`) |
| `sheets.rs` | Planilhas (spec 35): janela `sheet-<n>` por documento; o `Workbook` (`papeo-office`) vive numa thread própria por documento, que executa as tarefas dos comandos em ordem; registro com lock próprio; desfazer/refazer (conteúdo anterior ou reconstrução a partir da última gravação), copiar/colar, salvar por temporário e troca, pergunta ao fechar ou sair, janelas escondidas no bloqueio; `.csv` aberto pela conversão do crate e gravado pela extensão do caminho: `sheet_save(sheet, csvOk, force?)`/`sheet_save_as(sheet)` recebem a aba ativa e, num `.csv` ainda não confirmado na janela, falham com `csvConfirm` guardando o caminho para o salvar confirmado (R26); arquivo mudado no disco desde a abertura ou a última gravação falha com `changedOnDisk` (repetir com `force`), e nome completado que já existe, com `exists` |
| `writer.rs` | Documentos de texto (spec 50): janela `writer-<n>` por documento, registro `rótulo → sessão` com lock próprio (nunca junto do `AppState::lock()` nem durante criar janela); a sessão guarda o `Document` aberto (imutável), a última edição aceita (`writer_apply` valida gravando na memória), as imagens inseridas (`new:<n>`), caminho, data de modificação no disco (R17) e se é anexo em modo leitura (R19); abrir, salvar e gravar por temporário e troca fora da thread principal; pergunta ao fechar ou sair pelo mesmo fluxo das planilhas (`sheets::all_documents`/`continue_quit`); esconde as janelas no bloqueio; no Windows, o `.docx` de um anexo sem visualização abre aqui só para leitura e a janela fica com o temporário; exportar e imprimir em PDF (R18) gravam o `.docx` atual na memória, reabrem e paginam no crate, e imprimir abre o PDF no leitor por `pdf::open_generated` |
| `selftest.rs`, `selftest/perf.rs` | Autoteste no app de verdade (só com `--features selftest`). O processo pai cria e limpa o perfil temporário após a saída do app. `--perf` mede abertura, CPU, RAM e consultas de memória com páginas locais. |
| `whatsapp.rs` | WhatsApp pelo leitor do Papeo (spec 52): registro das contas (`Whatsapps`, lock próprio; ordem registro → guarda, nunca com o `AppState::lock()`), uma `Session` por conta vinculada no runtime do Tauri, eventos tratados em ordem num thread por sessão (`run_events`, geração como o IMAP), situação e contador em `Inner.wa` (`MailLive`), avisos por `notify::deliver` com `open = "wa:<jid>"`, comandos `wa_*`, resposta rápida (`quick_reply`) e desvincular |
| `speech.rs`, `speech_worker.rs` | Transcrição local de áudio (specs 58 e 59; `transcribe_for` serve o Talk e o e-mail: toma a vez, busca o arquivo podendo ser cancelado, avisa o andamento e o fim à janela que pediu, com o número do pedido, e só esse pedido é cancelado por ela): pasta dos modelos (`speech/`), download com retomada e conferência de tamanho e SHA-256, estado para as Configurações (`Speech`, lock próprio, nunca com o `AppState::lock()` nem com o guarda do WhatsApp) e o processo `papeo --speech-worker` (o mesmo executável, sai antes do `Builder`, um trabalho por processo): recebe a pasta do modelo e os bytes do áudio pelos quadros do leitor de PDF e devolve `audio` (a duração já decodificada), `progress`, `text` ou `error`; a vez de transcrever (`speech::begin`) é tomada no mesmo lock que confere o modelo, antes de quem chama buscar o áudio, e as limpezas da pasta dos modelos acontecem com esse lock, sem tirar o modelo instalado, o que a transcrição em andamento usa nem (fora de "Descartar" e de baixar o outro modelo) o download parado no meio; prazo de 10 vezes a duração (mínimo de 2 min, que vale até o processo dizer a duração), teto de memória do modelo (Job Object no Windows, vigia no macOS), prioridade abaixo do normal no Windows; cancelar, bloquear o app e o fim do prazo encerram o processo; o texto devolvido é tratado como dado de fora |
| `talk_labels.rs` | Etiquetas em mensagens do leitor do Talk (spec 60): o livro de cada conta na memória (`TalkLabels`, mutex próprio que cobre ler, mudar e gravar; a conta — sessão, servidor e id do usuário — é lida do `AppState` dentro dele, por um instante, e conferida de novo depois de gravar: se saiu ou mudou no meio, o que foi gravado é apagado; só bloquear o app no meio não conta), `list`, `set`, `remove`, `seen` (chamado por `talk::messages` e `talk::wait` com a resposta do servidor: a etiquetada apagada perde a cópia, a editada a atualiza) e as limpezas `forget` (sair da conta do Talk: memória e pasta), `account_changed` (o login pôs outra conta no lugar: a pasta da anterior sai), `prune` (a cada `talk::sync`: contas que saíram deixam a memória; com o mutex ocupado, fica para a próxima) e `drop_all` ("Esqueci o PIN"). O formato e as regras ficam em `papeo_core::talk_labels` |
| `pdf.rs`, `pdf_worker.rs`, `pdf_positions.rs`, `pdf_signatures.rs` | Leitor de PDF (spec 36): posição de leitura por arquivo em `pdf_positions.rs`; assinaturas guardadas do editor (spec 37 R18), cifradas com chave do cofre, em `pdf_signatures.rs`; janela `pdf-<n>` por documento, cada uma com um processo `papeo --pdf-worker` (o mesmo executável, sai antes do `Builder`) que recebe os bytes do PDF e responde por stdin/stdout em quadros `u32 cabeçalho | u32 carga | JSON | bytes` com tetos; um pedido por vez, prazo por pedido, teto de memória (Job Object no Windows, vigia por `sysinfo` no macOS); queda, prazo ou memória encerram o processo e emitem `pdf-worker-failed` à janela. Pedidos: abrir, metadados (com `signed` e `form`), anotações da página, campos de formulário da página, trechos de texto da página (sobre o original com as operações guardadas da última edição; fundo lido da imagem da página mostrada), PNG, texto, busca por faixa (corta o lote acima de 2 000 resultados), sumário, links, edição (spec 37: a lista inteira de operações em JSON, montada sobre o original pelo `papeo-pdf::edit`; o editado passa a ser o mostrado; com operações de páginas o arquivo é reescrito por inteiro), documentos de origem para `insertPages` (`AddSource`, apagados ao abrir outro), páginas extraídas num PDF novo, os documentos de origem juntados num PDF só, bytes do documento mostrado e o mostrado com o formulário achatado (sem mudá-lo), esses três com a proteção escolhida (spec 46); `Unlock { password }` para o PDF cifrado guardado na abertura; respostas grandes vão em JSON no payload. PDF com senha (spec 46): a senha vai no cabeçalho JSON do quadro (buffers zerados, `Debug` redigido), fica só em memória no trabalhador e na `Entry` da janela (para refazer o trabalhador caído) e nunca vai a disco, log, argumento ou variável de ambiente; o `/P` vale por operação no `papeo-pdf` (e na impressão), a cópia só na interface; gravar mantém o algoritmo, as senhas e as permissões do arquivo; inserir e juntar exigem que a fonte permita copiar e montar páginas (ou a senha de dono). Edição por janela (spec 37) com lock próprio, tomado antes do registro e do trabalhador e nunca na thread principal: lista de operações, cursor do desfazer, ponto salvo, bytes originais e os PDFs inseridos (para refazer o trabalhador caído com as operações; inseridos até 256 MB por janela) e tamanho/data do arquivo; "Juntar PDFs…" junta num trabalhador próprio e abre o resultado numa janela nova sem arquivo, marcada como não salva; o registro guarda uma cópia de "modificado" para fechar, sair e atualizar. Salvar grava por temporário e troca e põe de novo a marca de arquivo vindo da internet. Imagens das páginas pelo esquema `papeo-pdf` (`<base>/<rótulo>/<página>/<escala>.png`, escalas 0,25–4, só para a própria webview, `no-store`, 503 com mais de 12 na fila); registro com lock próprio; janelas escondidas no bloqueio |

### 4.1 Núcleo (`crates/papeo-core/src`)

| Módulo | Conteúdo |
|---|---|
| `service.rs` | `Service`, `ServiceKind`, ids e sessões, validação (nome, cor, emoji, zoom, URL, user-agent), `unique_name` |
| `settings.rs` | `Settings` e regras: `should_notify`, não perturbe, horário silencioso, modos e expediente |
| `probes.rs` | Diagnóstico dos sites: pontos de apoio por tipo, ausência há 10 min, se a resposta rápida continua oferecida |
| `diagnostic.rs` | Relatório de diagnóstico (spec 48): `ReportInput` (lista fechada, copiada campo a campo; nunca serializa `Settings`/`Service`), `build` (`papeo-diagnostico 1`, `chave=valor` ASCII igual nos dois idiomas, até 50 contas e 16 KB), `scrub` (identidade da pessoa e das contas, e-mail, URL, `servidor:porta`, IPv4/IPv6, caminhos, `svc-<hex>` → `[removido]`), `ErrorCode` (códigos fixos; outro texto vira `unknown`) e `ErrorRing` |
| `store.rs` | `services.json` (versão, carga tolerante, `.corrompido`) e backup |
| `organizer.rs` | Tarefas, repetição, contatos e anotações, apagados por 90 dias |
| `sync.rs` | Argon2id + XChaCha20-Poly1305, junção por registro |
| `mail.rs` | `MailAccount`, cliente IMAP mínimo (LOGIN, XOAUTH2, STARTTLS, IDLE), RFC 2047, provedores, SMTP derivado |
| `mailbox.rs` | Leitor: pastas (mUTF-7, RFC 6154), páginas, busca, marcações, mover, `APPEND`, `MessageView` com HTML limpo (ammonia) |
| `pin.rs` | PIN com Argon2id e espera crescente |
| `privacy.rs` | Texto das notificações conforme a prévia, `same_site`, ids de sessão |
| `i18n/` | Idioma das mensagens do Rust (spec 20): `Language`, `Lang`, `tr`/`trf`/`tk`; catálogo inglês em `en_app.rs` e `en_core.rs` (frase em português como chave) |
| `address_book.rs` | Endereços conhecidos por conta (spec 25): filtro de robôs e da própria conta, busca por começo de nome/endereço, teto de 3.000 |
| `mail_search.rs` | Filtros da pesquisa do leitor (spec 66): `SearchTerms` conferidos e virados em critérios IMAP |
| `mail_rules.rs` | Regras de e-mail (spec 71): `MailRule`, conferência e o que cada uma pega |
| `invitation.rs` | Convites de calendário: leitura, resposta iTIP `REPLY` (spec 69) e o evento enxuto para a agenda do computador (spec 74) |
| `mailbox/manage.rs` | Criar, renomear, excluir e esvaziar pastas pelo IMAP (spec 73) |
| `auto_backup.rs` | Nome, prazo e rodízio das cópias do backup automático (spec 76) |
| `signature.rs` | Assinatura formatada do leitor (spec 22) e texto com formatação (spec 31): limpeza do HTML (ammonia), versão HTML da mensagem, imagens `cid:` |
| `util.rs` | `parse_unread`, `safe_file_name`, `unique_path`, `attachment_view`, `clip` |
| `talk_labels.rs` | Etiquetas em mensagens do leitor do Talk (spec 60): `Book` (as etiquetas de uma conta: `load`, `save`, `set`, `remove`, `sync`), a cópia `Kept` dentro dos limites, o dono `Owner` e `observe` (o que uma resposta do chat diz de cada mensagem, também pela mensagem respondida: como está agora ou apagada) |

O núcleo não tem TLS: recebe um transporte `Read + Write` e o app entra
com o `native-tls`.

### 4.1.1 Documentos (`crates/papeo-office/src`, spec 35)

Rust puro, sem Tauri, como o núcleo. Por enquanto só planilhas: arquivo
sem perdas (etapa 1) e fórmulas com recálculo incremental (etapa 2). O app
ainda não usa o crate.

| Módulo | Conteúdo |
|---|---|
| `workbook.rs` | `Workbook`: abrir (`open`), ler células (`cell`, `cells_in` para a área visível), editar (`set` com `Input`; fórmula na forma do arquivo, validada e normalizada) e gravar (`save`). `set_locale`, `set_utc_offset_minutes`, `prepare_calc`, `recalc_all`. Formato: `style` (estilo resolvido de `CellView::style`) e `set_format` (retângulo até 65.536 células, `FormatChange`) |
| `calc.rs` | Motor de cálculo, montado na primeira edição: árvores por fórmula (filhas de compartilhada usam a da mestre com deslocamento), índice de dependências em baldes, recálculo só das dependentes e voláteis em ordem topológica, referência circular mostra 0. Resultados numa camada à parte; sem cálculo (R14), vale o valor gravado |
| `formula/` | Analisador e impressor em inglês (arquivo, `_xlfn.`) e português (tela) (`parse`, `to_file`, `to_display`, `display_to_file`, `file_to_display`); avaliador com as regras de coerção e comparação do Excel (`eval.rs`); funções por família em `functions/` (cerca de 200, anexo A da spec 35 incluso); `locale.rs` com a tabela de nomes |
| `workbook/layout.rs`, `workbook/sheets.rs` | Estrutura (R5, R10, R11): `insert_rows`/`delete_rows`/`insert_cols`/`delete_cols`, `structure_warnings`, `add_sheet`/`rename_sheet`/`move_sheet`/`delete_sheet`, `set_col_width`, `set_row_height`, `set_freeze`, `merge`/`unmerge`, `sheet_layout`. Muda a memória na hora (fórmulas que mudam de texto viram edições; compartilhadas cortadas viram comuns) e guarda um registro de passos (`Step`) refeito em ordem sobre o XML original na gravação |
| `structure.rs`, `sheet_layout.rs`, `formula/adjust.rs` | Reescrita do XML pelos passos (linhas/células, mesclas, CF, validação, filtro, links, comentários, desenhos, VML, tabelas, gráficos, nomes, lista de abas, relações, tipos) e o ajuste de referências como o Excel |
| `styles.rs` | `styles.xml`: formatos de número, fontes, preenchimentos e `cellXfs` com alinhamento e quebra; cores RGB, indexadas e de tema (`theme1.xml`) com `tint`. Estilo novo reaproveita ou acrescenta fonte, preenchimento, `numFmt` (ids a partir de 164) e `xf` no fim das listas, sem mexer nos existentes |
| `numfmt.rs` | Códigos de formato de número do Excel (seções, condições, cores, datas e horas, `[h]`, frações, moeda `[$…-416]`, "Geral") → texto da célula no idioma; formatos internos 0–49; usado também por TEXTO |
| `csv.rs` | CSV (R25, R26): `csv_to_xlsx` decodifica (UTF-8 com/sem BOM, UTF-16 com BOM, Windows-1252), acha o separador (`sep=`, ou o que divide as primeiras linhas igual: tabulação, `;`, `,`) e monta um pacote `.xlsx` de uma aba (números, % e datas pelo idioma; `=…`, zero à esquerda e mais de 15 dígitos ficam texto); `Workbook::to_csv` grava os valores mostrados de uma aba em UTF-8 com BOM, `;` (pt) ou `,` (en), CRLF. Limite de 100 MB (`MAX_CSV_BYTES`) |
| `package.rs` | Pacote zip: recusa não-zip e cifrado (OLE), limite de 500 MB descompactado conferido na leitura (zip-bomba), relações (as externas nunca são seguidas) |
| `read.rs` | Workbook, textos compartilhados (rich text sem fonética, escape `_xHHHH_`) e abas para a grade; aceita células e linhas sem `r` e prefixo de namespace |
| `grid.rs` | Grade compacta: célula de 16 bytes, fórmula e valor guardado à parte, textos em arena (cerca de 29 B por célula com fórmulas) |
| `write.rs` | Gravação por recorte: troca só as células editadas e copia o resto do XML; as outras partes vão sem recomprimir. Fórmula editada sai com o valor calculado; fórmula recalculada não editada troca só `<v>` e `t`; célula só reformatada troca só o `s`; `styles.xml` recebe os estilos novos no fim das listas. Depois de inserir/excluir, só a aba da operação e as partes que apontam para ela mudam. `fullCalcOnLoad` e remoção do `calcChain` ao editar |

Invariante: tudo o que não foi editado nem recalculado sai byte a byte
igual (spec 35 R9; `tests/xlsx.rs`). Recalculadas são as dependentes das
edições, as voláteis (AGORA, ALEATÓRIO, INDIRETO, DESLOC…) e as fórmulas
que vieram sem valor; delas muda só o `<v>`/`t`, e nunca de célula com
metadados de valor (`vm`). Na dúvida, o motor deixa a célula não calculada
e mantém o valor gravado, inclusive em quem depende dela (R14). A avaliação
é recursiva (altura de fórmula até 256, nomes somados até 384 níveis): o app
deve calcular numa thread com pilha explícita de 8 MB
(`std::thread::Builder::stack_size`), nunca na thread principal. A célula mestre de uma fórmula
compartilhada do Excel ainda não pode ser editada
(`Error::SharedFormulaMaster`; desfazer a fórmula compartilhada fica com a
etapa 4, que já reescreve fórmulas). Fórmulas de matriz antigas
(`t="array"` sem `cm`), referências externas, 3D e estruturadas ficam com
o valor gravado (R14).

Matrizes dinâmicas (spec 45): fórmula digitada no Papeo e fórmula do
arquivo com `cm` ligado ao `XLDAPR` de `xl/metadata.xml` são
`FormulaKind::Dynamic`; resultado maior que 1×1 "derrama" para a direita e
para baixo. O registro das áreas fica em `Grid.spills` (origem → canto);
`calc.rs` calcula com uma camada provisória e devolve as escritas
(`take_spill_writes`), que `Workbook::apply_spills` grava como edições de
valor. Área ocupada, mesclada, fora da aba ou acima de 1 milhão de células
dá `#SPILL!` com o motivo (`SpillWhy`). Célula derramada é só leitura
(`Blocked::Spill`). `A2#` é `ANCHORARRAY(A2)` no AST e no arquivo. Na
gravação, a origem sai com `cm`, `<f t="array" ref>` do tamanho atual e as
células da área só com valor; o `metadata.xml` é criado (parte, `Override`
`…sheetMetadata+xml` e relação `…/sheetMetadata`) se faltar; se existir sem
`XLDAPR`, a fórmula nova sai como matriz antiga, sem tocar no metadado.
Metadado, `cm` ou `ref` inconsistente mantém a célula como matriz antiga,
com os bytes originais.

### 4.1.2 Documentos de texto (`crates/papeo-office/src/docx`, spec 50)

Etapas 1 e 2: leitura e gravação no crate; etapa 3: a janela de documento
(`writer.rs`, `Writer.svelte`) mostra o documento; etapa 5: motor de páginas
e PDF (`docx/layout/`).
`Document::open(bytes)` devolve o modelo (`docx/model.rs`): blocos
`Paragraph`, `Table` e `Kept` com id estável e o intervalo de bytes no XML
de origem (`src`), parágrafo com itens em linha na ordem do arquivo
(trechos com formatação resolvida, tabulações, quebras, imagens, chamadas de
nota e de comentário, marcas invisíveis e conteúdo travado), seções,
cabeçalhos e rodapés por parte, notas, comentários e links. Os intervalos
são a base da gravação por recorte da etapa 2.

| Módulo | Conteúdo |
|---|---|
| `docx/mod.rs` | Abertura: pacote (o `package.rs` das planilhas), `[Content_Types].xml`, parte principal pela relação `officeDocument`; recusas (R20): não-zip e pacote sem parte do Word `NotDocx`, contêiner OLE com `WordDocument` `OldWord`, com `EncryptedPackage` `Encrypted`, tipo `macroEnabled` ou `vbaProject.bin` `MacroEnabled`, limite de 500 MB `TooLarge`. Tema (fontes `+mj`/`+mn`), `settings.xml` (`trackRevisions`, `evenAndOddHeaders`, `defaultTabStop`), seções com cabeçalhos/rodapés herdados da anterior, histórias de cabeçalho, rodapé, notas (sem separadores) e comentários. `image(part)` só lê partes usadas como imagem |
| `docx/props.rs` | `rPr`/`pPr`/`sectPr`/bordas em camadas (`None` = não diz); medidas em twips, aceitando `pt`/`in`/`cm` do OOXML estrito |
| `docx/styles.rs` | `styles.xml`: padrões do documento, cadeia `basedOn` sem ciclos (até 32), estilos de parágrafo, caractere, tabela (bordas, alinhamento, recuo, margens das células; sem formatação condicional) e numeração |
| `docx/numbering.rs` | `numbering.xml` e contagem como o Word: contador por definição abstrata, `startOverride` no primeiro uso do `numId`, `lvlRestart`, `isLgl`, `numStyleLink`, formatos (decimal, romanos, letras repetidas, `decimalZero`), marcadores das fontes Symbol/Wingdings em Unicode |
| `docx/body.rs` | Histórias: ordem de resolução padrões → estilo da tabela → estilo do parágrafo → nível da lista → direta (parágrafo) e → estilo de caractere → direta (trecho); campos complexos e simples pelo último resultado (campo que atravessa parágrafos trava os parágrafos, `Lock::Field`); alterações controladas travam o parágrafo (`Lock::Revision`); desenho, VML, objeto, equação, controle de conteúdo, `altChunk` e elementos desconhecidos viram itens/blocos travados com o texto gravado; `mc:AlternateContent` lido pela primeira escolha; tabelas com `gridSpan`, `vMerge` (`row_span` calculado), linhas embrulhadas em `sdt`; aninhamento limitado a 64 níveis |
| `docx/edit.rs` | Edição que a interface manda: o corpo na ordem nova, `Keep(id)` ou bloco reescrito com `from`; tabelas por linha e célula (mantida ou nova); listas novas por chave; imagens novas por índice |
| `docx/write.rs` | `Document::save(&Edit)`: valida (`Error::BadEdit`), recorta o `document.xml` (blocos e lacunas originais byte a byte), funde filhos de `pPr`/`rPr`/`tcPr`/`trPr` na ordem do esquema, acrescenta listas (`numbering.xml`), estilos embutidos, imagens (relação, `Default`, `docPr` único); demais partes sem recomprimir |
| `docx/blank.rs` | Documento novo (A4, margens de 2,5 cm, Calibri 11) e estilos embutidos; `Document::style_format` (em `mod.rs`) dá a aparência de um estilo, inclusive embutido ausente, para a tela |
| `fonts.rs` | Pastas de fontes do sistema, famílias pela tabela `name` e faces (`faces`: nomes de família em todos os idiomas, peso e itálico pela `OS/2`); lê só o diretório e essas tabelas; `.ttc` com até 64 fontes; só arquivo comum |
| `docx/layout/font.rs` | `FontBook`: fontes das pastas dadas (as do sistema; nos testes, fixas) achadas por nome, itálico e peso mais perto; substitutas de métricas iguais (Calibri→Carlito, Arial→Liberation Sans…), família genérica (serifa, mono, sem serifa) e a fonte de reserva do app (Noto Sans do `papeo-pdf`); caractere ausente vai a fontes de cobertura ampla; negrito e itálico ausentes simulados; arquivos lidos só quando usados (até 64 MB) |
| `docx/layout/text.rs` | Parágrafo em linhas: trechos com maiúsculas e versaletes, rótulo da lista com tabulação até o recuo, modelagem pelo `harfrust` por corrida de fonte e nível bidirecional, quebras do UAX 14 (`unicode-linebreak`; palavra maior que a linha é cortada), tabulações padrão e do deslocamento, alinhamento (justificado só depois da última tabulação e fora da última linha), ordem visual (`unicode-bidi`), altura da linha pelas métricas do Windows da fonte e a regra (múltiplo, exata, no mínimo), sublinhado, tachado, realce e links só `http`/`https`/`mailto` ou para marcadores do documento (destino no topo do parágrafo do marcador, na página dele); campos `PAGE` e `NUMPAGES` calculados nos cabeçalhos e rodapés |
| `docx/layout/page.rs` | Fatias (linhas de parágrafo e de tabela) e paginação: "manter com o próximo", "manter linhas juntas", viúvas e órfãs, quebra de página antes e dentro, seções (página nova, par, ímpar ou contínua com o mesmo tamanho), cabeçalho e rodapé por página (primeira, pares, padrão) empurrando o corpo, notas de rodapé no pé da página que as chama, notas de fim depois do corpo; tabelas com grade, margens internas (`tblCellMar`), mesclas, bordas, sombreamento e linhas de cabeçalho repetidas; fatia maior que a página vai assim mesmo |
| `docx/layout/pdf.rs` | PDF 1.7 escrito à mão: fontes Type0 `Identity-H` em subconjunto (`subsetter`, TrueType em `FontFile2`, CFF em `FontFile3`) com `/ToUnicode` pelo texto de cada aglomerado, ajuste `TJ` das posições da modelagem, imagens (JPEG como está, PNG decodificado com máscara de transparência, outros como quadro), links como anotação `URI`; sem data nem identificador aleatório (mesmos bytes para o mesmo documento e as mesmas fontes) |

Relações externas (`TargetMode="External"`) só entram como texto de link
(`parse_rels_with_external`); imagem ligada (`r:link`) vira
`KeptKind::LinkedImage` e nunca é buscada (R21).

### 4.1.3 WhatsApp nativo (`crates/papeo-whatsapp`, spec 52)

Cliente do protocolo multi-dispositivo do WhatsApp Web pela biblioteca
`whatsapp-rust` (MIT, não oficial), sem Tauri. O Papeo vira mais um
aparelho conectado da conta ("Papeo", presença manual para o celular
continuar notificando).

| Arquivo | Papel |
|---|---|
| `session.rs` | `Session::start` (pasta da conta, SQLite `wa.db` com as chaves, WebSocket rustls/ring, HTTP próprio, QR ou código pelo número), `send_text`, `mark_read` (por remetente em grupo), `logout`, `stop`; `chat_jid` confere o destino |
| `http.rs` | `HttpClient` da biblioteca sobre o `reqwest` do Papeo (TLS do sistema, só `https:`, sem redirecionar, teto de 32 MB lido inteiro, download em fluxo) |
| `content.rs` | `parse`: texto de qualquer formato, tipo de mídia, citação, reação, apagada, editada |
| `event.rs` | `WaEvent` (QR, vinculado, conectado, mensagem, histórico…) sem tipos da biblioteca; histórico com teto por conversa |
| `qr.rs` | QR em SVG (tela) e em texto (exemplo `medir`) |
| `store.rs` | Conversas e mensagens guardadas (`chats.json` e `msgs/<hash>.json`, gravação atômica): teto de 500 conversas e 500 mensagens por conversa (10.000 com `keep_more`, spec 54; as mais antigas pedidas ao celular além do teto ficam em `older`, só na memória, até 5.000 por conversa, sempre antes do disco: o corte do disco passa a elas as que saem, limpar ou apagar a conversa as tira, juntar LID e número as descarta; `apply_older` as junta sem mexer na conversa), LID e número viram a mesma conversa (`learn`, `canonical`), não lidas, silenciadas, reações, apagadas e editadas, arquivadas, fixadas, trancadas, marcadas como não lidas, lembretes, favoritas e encaminhadas; a mídia cifrada (chaves para baixar) nunca vai à tela (`Msg::for_ui`); `store/stories.rs`: status das últimas 24 h (`status.json`) e a agenda sincronizada (`contacts`); `store/labels.rs`: etiquetas em mensagens (spec 57: `labels.json` e a cópia do áudio em `labels/`; a cópia da mensagem acompanha edição e apagada para todos mesmo depois que ela sai do histórico, com a mesma conferência de autoria; sai com "apagar para mim" e com a conversa, segue a conversa de LID para número) |
| `session/call.rs` | Chamadas (spec 53, recursos `voip-mlow` e `voip-relay-native` da biblioteca): `on_call` tira as ofertas, perdidas e as atendidas ou recusadas noutro aparelho do `translate` e emite `CallRing`, `CallGone` e `CallState`; `CallBook` (tocando, até 8 e 60 s; a em curso com o `CallHandle`); `call_accept`, `call_start`, `call_reject`, `call_end`, `call_mute`; `follow` acompanha a chamada até `Ended`. Som em blocos de 960 amostras `i16` a 16 kHz por `async_channel` |
| `audience.rs` | `recipients`: para quem vai o status, pela privacidade do celular aplicada à agenda, sempre em LID; recusa "Amigos próximos", lista personalizada, agenda ausente, excluído sem LID conhecido e mais de 5000 |

Sem frases da interface no crate: o app monta os resumos no idioma da
pessoa. `examples/medir.rs` vincula pelo terminal e mostra a memória;
`examples/chamar.rs` (recurso `chamadas`, com `cpal`, fora do app) liga e
atende pelo terminal.

### 4.1.4 Transcrição de áudio (`crates/papeo-speech`, specs 58 e 59)

Áudio → texto com o Whisper pelo `candle` (Rust puro, só processador),
sem Tauri e sem rede. Lê Opus em Ogg, MP3, AAC (em M4A/MP4 ou solto) e
WAV, reconhecendo o formato pelo conteúdo. Roda só dentro do processo
`--speech-worker`.

| Arquivo | Papel |
|---|---|
| `ogg.rs` | Leitor próprio de Ogg: primeiro fluxo, `OpusHead` (versão até 15, família 0, 1 ou 2 canais), `OpusTags` obrigatório, pacote de até 128 KB; cauda cortada é tolerada |
| `audio.rs` | `decode_any`: Opus → mono a 16 kHz (`opus-decoder`, Rust seguro; aplica o `pre_skip` e o fim declarado) e, para o resto, o `symphonia` (Rust puro, MPL-2.0; só MP3, AAC, MP4 e WAV ligados), com a mistura para mono a cada pacote; pacote recusado é pulado e maioria recusada é arquivo danificado |
| `resample.rs` | Conversão de qualquer taxa (4 a 192 kHz) para 16 kHz em fluxo, pacote a pacote: seno cardinal com janela de Hann, de tabela; a memória não cresce com a taxa do arquivo |
| `chunks.rs` | Trechos de até 28 s, cortados no intervalo de 0,3 s mais quieto dos últimos 10 s |
| `whisper.rs` | `Engine::load` (pasta com `config.json`, `tokenizer.json`, `model.safetensors`, 80 faixas de mel) e `transcribe` (guloso, sem marcas de tempo, com recuo de temperatura de semente fixa); idioma `pt` ou `en` |
| `models.rs` | Catálogo fixo: `base` e `small` da OpenAI em `huggingface.co`, com revisão (commit), tamanho e SHA-256 de cada arquivo, memória usada e teto do processo |

Limites em `lib.rs`: 64 MB (o WhatsApp aplica os 16 MB dele), 30 minutos
e 20.000 caracteres; `looks_like_audio` é a triagem pelo começo do
arquivo, para o app recusar sem abrir o processo.
`examples/transcrever.rs` mede o motor pelo terminal. No perfil de versão
(`opt-level = "s"`), o crate e o cálculo (`candle-*`, `gemm*`,
`opus-decoder`) compilam com `opt-level = 3`.

### 4.2 Interface (`src/`)

`main.ts` escolhe o componente raiz por `window.__PAPEO_VIEW` ou pelo hash
da URL e o importa com `import()`: cada janela baixa só o código da própria
tela (spec 39). As demais raízes (`reader`, `compose`, `pdf`, `sheet`,
`writer`, `documents`) seguem o mesmo caminho. A janela de documento de
texto (`Writer.svelte`, spec 50) desenha o modelo pelo DOM (`writer/render.ts`,
nunca HTML do arquivo) a partir de `writer/model.ts`; a edição (etapa 4) é
um `contenteditable` controlado: cada `beforeinput` vira uma operação de
`writer/edit.ts` sobre o modelo, `writer/dom.ts` converte a seleção, só os
blocos mudados são redesenhados e o corpo vai ao backend como edição
(`writer_apply`) na pausa. Módulos puros testados em
`tests/writer-model.test.mjs` e `tests/writer-edit.test.mjs`:

| Valor | Raiz | Janela |
|---|---|---|
| (nenhum) | `App.svelte` | `main` (webview `ui`) |
| `popover` | `Popover.svelte` | mini janela |
| `preview` | `PreviewBar.svelte` | barra da prévia de links |
| `attachment` | `AttachmentBar.svelte` | barra da visualização de anexo |

`App.svelte` tem três páginas (`home`, `settings`, `tasks`) e reúne
`Sidebar`, `Topbar`, `Home`, `Settings`, `Tasks`, `ContactPanel`,
`MailReader`/`MailComposer`, `LockScreen`, `WhatsNew`, os diálogos
(`AddServiceDialog`, `CustomizeDialog`, `MailDialog`, `CommandPalette`,
`ContextMenu`, `ConfirmDialog`) e o atalho de teclado global. Leitores,
Configurações, Tarefas, Documentos e os diálogos maiores vêm por
`lazy()` (`lazy.svelte.ts`): carregam na primeira vez que aparecem ou com
o app ocioso. A fila antecipa leitores só para contas que os usam no modo
atual e na janela principal. `DetachedReader` importa o leitor da conta
quando recebe o estado, sem pré-carregar os outros. Configurações verifica
o índice de versões e só o fluxo de exibição importa o histórico de notas.
O leitor do WhatsApp (spec 52) é `WhatsAppReader.svelte`,
com os textos em `whatsapp/format.ts` e o mock de `pnpm dev` em
`whatsapp/mock.ts`. `MailReader` se divide em `src/lib/mail/` e `Settings` em
`src/lib/settings/` (uma seção por arquivo). Também há
módulos TypeScript puros (`when.ts`, `tasks.ts`, `quickReplies.ts`,
`notes.ts`, `settingsIndex.ts`, `globalSearch.ts` da busca global da
spec 47), testados em `tests/`. A paleta (`CommandPalette.svelte`) abre
pelo ⌘K e, em modo "tudo", pelo Ctrl/Cmd+Shift+F (menu nativo
`go:search-all` no macOS): grupos E-mail (lista guardada na hora, servidor
depois de 400 ms), Talk (salas já pedidas uma vez por `talk_rooms`),
Documentos (`docs_recent`), Tarefas e Anotações; nada é buscado nas
webviews `svc-*` e os resultados ficam só na memória da paleta.

`api.ts` é a única porta para o backend: um envoltório `invoke` por
comando, os tipos do `Snapshot` e as assinaturas de eventos.

Idioma (spec 20): `i18n.svelte.ts` (`t`, `tk`, `locale`, `setLang`) com o
catálogo inglês em `i18n/en/*.ts`, um arquivo por área, a frase em
português como chave, baixado só quando o inglês é usado (`main.ts` espera
`i18nReady` antes de montar). `App` e `Popover` seguem `Snapshot.lang`; as barras
de prévia e de anexo leem `window.__PAPEO_LANG` ao abrir.
`tests/i18n.test.mjs` confere que toda frase marcada (interface e Rust)
tem inglês. Trocar o idioma (`set_preferences` com `language`) aplica o
idioma ao processo, refaz o menu do macOS na thread principal (fora do lock)
e a bandeja no `publish`.
`devMock.ts` simula o backend com `mockIPC` para `pnpm dev` no navegador. Os
parâmetros `?demo`, `?modos`, `?alertas`, `?semhello`, `?update`,
`?semsync`, `?windows` e `?outro` montam cenários.

## 5. Modelo de dados

### 5.1 Serviço (conta)

`Service` (`service.rs`): `id` (`svc-` + 12 hex, vira rótulo de webview),
`kind` (`whatsapp`, `telegram`, `discord`, `gmail`, `outlook`, `email`,
`custom`, `slack`, `teams`, `nextcloud`), `name` (até 40), `url`, `session` (32 hex, vira nome de pasta),
`hibernate_after_minutes`, `notifications`, `muted_until`, `color`,
`emoji`, `media` (perguntar/permitir/bloquear), `zoom` (0,5–2,0),
`user_agent`, `context` (trabalho, pessoal ou os dois), `talk`
(`TalkAccount`, só Nextcloud: `server`, `user`, `uid` e `site`, spec 51
P2: `true` = conectada só para os arquivos, o Talk segue pelo site, sem
leitor nem vigia; ausente lê `false`; `Service::talk_reader`),
`whatsapp_reader` (spec 52: WhatsApp pelo leitor do Papeo, só no tipo
WhatsApp; ausente lê `false` e `false` não é gravado; `Service::wa_reader`,
`ServiceView.whatsapp_reader`) e `mail`
(`MailAccount`, opcional, com a `signature` do leitor, até 2000
caracteres, e a `signature_html` formatada, até 600 KB com as imagens,
spec 22; a formatada não vai no `Snapshot`: `ServiceView.signature_rich`
e o comando `mail_signature`; e os `aliases`, outros endereços da pessoa
naquela conta, até 20, em minúsculas, gravados por `set_mail_aliases` e
usados só para tirar a pessoa dos destinatários de "Responder a todos",
spec 09 R20; ausente lê vazio e vazio não é gravado).

O e-mail escrito no leitor (`Draft`, comandos `mail_send`,
`mail_save_draft`, `mail_send_later`) ganhou `body_html` opcional (spec 31):
o HTML do editor com o marcador da assinatura (U+E000), limpo de novo no
backend (`signature::html_body`). `mail_open_draft` devolve `body_html`
limpo quando o rascunho tem parte HTML. `receipt` (spec 56, opcional,
`false` em arquivo antigo) pede confirmação de leitura: vira o cabeçalho
`Disposition-Notification-To` com o endereço da conta, também no rascunho
salvo (é dele que `mail_open_draft` lê a escolha de volta). `delivery`
(spec 61, opcional, `false` em arquivo antigo) pede a confirmação de
entrega: o pedido vai no envelope SMTP, não na mensagem; só o rascunho
salvo leva o cabeçalho próprio `X-Papeo-Delivery`, de onde
`mail_open_draft` lê a escolha de volta.

Capacidades por tipo: resposta rápida e conversas recentes só em WhatsApp e
Telegram (`supports_chat`). Vigia IMAP em Gmail, "Outro e-mail" e Outlook,
este só com o login da Microsoft.

### 5.2 Configurações

`Settings` (`settings.rs`, `serde(default)`): não perturbe e horário
silencioso, pasta de downloads, bandeja e início escondido, prévia das
notificações, proteção de tela, bloqueio, aparência, atualizações
(`updates`: `check`, `noticeSeen`, `auto` e `autoAsked`; os dois últimos são
da spec 10 R8–R9 e leem `false` em arquivo antigo; gravados por
`set_updates(check, auto?)`; `set_update_hold(hold)` só guarda na memória
que a webview da interface tem algo por enviar, R11), recarga
por memória, links, anexos, captura de voz, respostas prontas, modo e
expediente, hibernar fora do modo, moldura da conta, modo de diagnóstico e
espera para desfazer o envio de e-mail (`mail_undo_secs`: 0, 5, 10 ou 20),
onde o leitor abre o editor (`mail_compose`: `tab` padrão ou `window`;
spec 38),
resumo ao sair do silêncio (`silence_summary`), busca global no servidor
de e-mail (`mail_global_search`, padrão ligado; arquivo antigo lê ligado;
spec 47), lista do leitor agrupada em conversas (`mail_threads`, padrão
desligado, vai no backup e na sincronização; spec 40), ler e-mail sem rede
(`mail_offline`, padrão desligado; só o booleano vai no backup e na
sincronização; desligar apaga o guardado; spec 42), espaço do e-mail sem
rede (`mail_offline_quota`: `mode` `perAccount` padrão ou `total`,
`totalMb` e `accounts` id → MB; valores fora da lista valem o mais próximo
abaixo; arquivo antigo lê por conta, 200 MB; vai no backup e na
sincronização; a cota de uma conta removida sai; spec 49), tempo de uso
(`usage_tracking`, padrão desligado e deste computador: restaurar backup não
muda; spec 33), cartões do Início (`home_order` e `home_hidden`: ids em
texto de `HOME_CARDS`; desconhecidos e repetidos saem no `sanitized`;
vazios = padrão; vão no backup; spec 34), autor das anotações de PDF
(`annotation_author`: ausente = ainda não perguntado, vazio = sem autor,
até 100 caracteres; vai no backup; spec 37) e idioma (`language`:
`system`, `pt` ou `en`; instalação nova começa em `system`, arquivo
antigo sem o campo lê `pt`).

### 5.3 Organizador

Tarefa: texto, `due`, `remind_at`, `reminded`, `contact`, `repeat` (dia,
dias úteis, semana, mês) com âncora, `done_at`, `updated_at` e `deleted`
(apagado). Contato: serviço, conversa e anotação (até 20.000 caracteres).
Limites: 5.000 tarefas, 2.000 contatos. Apagados ficam 90 dias.

## 6. Arquivos persistidos

Todos ficam na pasta de dados do app (`app_config_dir`/`app_data_dir`).

| Arquivo | Dono | Formato e regras |
|---|---|---|
| `services.json` | `store.rs` | `version` 2, lido campo a campo (`store::lenient`). Versão mais nova, ou serviço/configurações que não desserializam (tipo de serviço desconhecido, valor fora da faixa): mostra o que entende e a sessão grava em `services.sessao.json` (o original fica). Serviço que desserializa mas não passa na validação: descartado sozinho, com cópia do original. Ilegível: vai para `.corrompido` e entram os padrões. Sem permissão de gravação: a sessão grava em `services.sessao.json`. Campos só locais: `pending_removal`, `open`, `lock_pin` |
| `organizer.json` | `organizer.rs` | `version` 1. Versão mais nova bloqueia a gravação. Inválido: renomeado para `.corrompido-<s>` e começa vazio |
| `update-hidden` | `updater.rs` | Marca de uma linha (segundos Unix) gravada antes de uma instalação sozinha feita com a janela escondida; lida e apagada ao abrir, vale 10 min (spec 10, R13). Fora do backup e da sincronização |
| `update-seen` | `updater.rs` | Duas linhas: a versão disponível e quando este Papeo a viu pela primeira vez (segundos Unix); a instalação sozinha espera 24 h a partir daí (spec 10, R10). Outra versão ou hora inválida recomeçam. Fora do backup e da sincronização |
| `sessions/<session>/` | `sessions.rs` | Dados do site (Windows). No macOS, `WKWebsiteDataStore` pelo identificador da sessão |
| `sessions/<session>/papeo-whatsapp/` | `whatsapp.rs`, `papeo-whatsapp` | WhatsApp pelo leitor (spec 52), também no macOS: `wa.db` (SQLite da biblioteca: chaves e estado do protocolo, sem cifra, como o IndexedDB do WhatsApp Web), `linked` (marca de conta vinculada), `chats.json` (`chats` com arquivada, fixada, trancada, marcada como não lida, o lembrete local e quando ele voltou, o prazo das temporárias, o tamanho do grupo e `keepMore`, guardar até 10.000 mensagens, spec 54, ausente quando desligado; `lidPn`, `names`, `keepArchived`, ausente até o WhatsApp informar = manter; `contacts`: a agenda que o celular sincroniza, número, LID e nome, até 10.000), `status.json` (status das últimas 24 h, até 500: os dos contatos com "visto", os meus com quem viu, até 5000, e, nos publicados pelo Papeo, para quem foram, em LID, para poder apagar; a mensagem codificada para a mídia nunca vai à tela) e `msgs/<sha256 do jid, 12 bytes em hex>.json` (até 500 mensagens, ou 10.000 com `keepMore`, com a situação das minhas, linhas de chamada da spec 53 — id `call:<código>`, `kind: other` e `call` com vídeo, grupo, resultado e segundos, também na prévia da conversa; `kind` desconhecido vira `other` —, menções, prévia de link, localização, contatos, enquete com votos e o segredo dela, que nunca vai à tela; visualização única sem conteúdo; em grupo de até 256 outros, quem recebeu e quem leu as minhas 20 últimas até todos, nunca na tela) e `media/<sha256 da conversa e do id, 16 bytes em hex>` (mídia já baixada, decifrada, até 500 MB; as menos usadas saem primeiro; arquivo acima de 64 MB não entra), `labels.json` (spec 57: `{v: 1, labels}`, até 500 etiquetas com chave, conversa, nome até 40, anotação até 500, quando foi posta e a cópia enxuta da mensagem — texto até 4.000, sem miniatura, citação nem o que serve para baixar a mídia; arquivo com `v` maior não é lido nem regravado; ilegível vira `labels.json.bad` e, se nem isso der, também não é regravado; entradas são lidas uma a uma, com os mesmos limites de quem grava; com entrada malformada, o arquivo como estava é copiado para `labels.json.bad`; ao abrir, arquivo de `labels/` sem etiqueta sai e cópia que sumiu deixa de constar) e `labels/<chave, 16 bytes em hex>` (cópia decifrada do áudio ou da voz etiquetada, até 16 MB cada e 300 MB por conta). Mensagem de voz ou áudio pode levar `transcript` (spec 58: a transcrição feita neste computador, numa linha, até 20.000 caracteres; ausente quando não há), nos arquivos de `msgs/` e na cópia de `labels.json`, sem mudar a versão. Grava no máximo a cada 2 s e ao sair (as etiquetas, também na hora em que mudam). Sai junto com a pasta da sessão (remover a conta, apagar os dados, "Esqueci o PIN") e ao desvincular; desvinculado pelo celular, apaga chaves e conversas. Fora do backup e da sincronização |
| `app_local_data_dir/communication/<id>/` | `communication.rs` | Um arquivo cifrado por identidade, com chave no cofre, revisões e limite de 4 MiB por arquivo. Pendências, contatos, favoritos, modelos, buscas, etiquetas, escolhas de caixa e espaços. Fora de backup e sincronização (spec 62) |
| `mail-secrets.json` | `secrets.rs` | Só macOS. Senha presa a host, porta e usuário, modo 0600. No Windows, Gerenciador de Credenciais. Também guarda a senha de app do Talk (spec 29): `host` = servidor, `port` 0, `user` = login. Ilegível: vai para `.corrompido` antes de gravar; existindo sem abrir, nada é gravado por cima. "Esqueci o PIN" apaga o arquivo e as cópias |
| `sessions/<session>/papeo-talk/` | `talk_labels.rs`, `papeo_core::talk_labels` | Etiquetas em mensagens do leitor do Talk (spec 60), também no macOS: `labels.json` (`{v: 1, owner: {server, uid}, labels}`, gravação atômica, até 500 etiquetas com conversa — token —, nome da conversa, nome até 40, anotação até 500, quando foi posta e a cópia da mensagem: número, autor, se é própria, data, texto até 4.000, nomes de até 10 arquivos e `deleted`). Arquivo de outra conta (`owner` diferente) é apagado ao ser lido, com o `labels.json.bad`, e a pasta inteira sai quando o login troca a conta por outra; com `v` maior não é lido nem regravado; ilegível vira `labels.json.bad` e, se nem isso der, também não é regravado; entradas são lidas uma a uma, com os mesmos limites de quem grava, e, com entrada malformada, o arquivo como estava é copiado para `labels.json.bad`. Sai ao desconectar o Talk e com a pasta da sessão (remover a conta, sair da conta, "Esqueci o PIN"). Fora do backup, da sincronização e do diagnóstico |
| `speech/<modelo>/` e `speech/<modelo>.part/` | `speech.rs` | Modelo de transcrição (spec 58), `base` ou `small`: `config.json`, `tokenizer.json`, `model.safetensors` e `ok` (a revisão; só existe depois de tamanho e SHA-256 conferidos). Só a pasta com o `ok` da revisão do catálogo vale; com duas, a de `ok` mais novo. `<modelo>.part/` é o download em andamento ou parado por falha de rede (continua por `Range`; cancelar apaga). Não é dado da pessoa: fica ao bloquear e em "Esqueci o PIN"; fora do backup e da sincronização |
| `sync.json` | `sync.rs` | Token do Google, chave derivada e base da junção, modo 0600. Inválido: `.corrompido` e padrões; existindo sem abrir: nada é gravado nesta sessão |
| `webcrypto-master.key` | `webcrypto.rs` | macOS 15+, 16 bytes, 0600 |
| Backup (`*.json` exportado) | `store.rs` | `kind: "papeo-backup"`, validação estrita, inclui o organizador visível, nunca o PIN nem as atualizações |
| `app_cache_dir/anexos/` | `attachment.rs` | Temporários da visualização de anexos (sites e e-mail), apagados ao fechar e ao abrir |
| `mail-contacts.json` | `address_book.rs` | Em `app_local_data_dir`. Endereços que cada conta do leitor usou (nome, endereço, contagens, última vez), por `id` do serviço. Ilegível: começa vazio. Sai junto com o IMAP da conta (`mail::forget`). Fora do backup e da sincronização |
| `auto-backup.json` | `auto_backup.rs` | Em `app_local_data_dir` (spec 76): pasta escolhida, identificador deste computador, última cópia, última tentativa e último erro. Fora do backup e da sincronização |
| `mail-rules.json` | `mail_rules.rs` | Em `app_local_data_dir` (spec 71). Por `id` do serviço: `login`, UIDVALIDITY e último UID visto na Caixa de Entrada, e as marcas das últimas 500 mensagens tratadas. Sem texto dos e-mails. Ilegível ou de outro login: recomeça do e-mail mais novo. Sai com `mail::forget` e com "Esqueci o PIN". Fora do backup e da sincronização |
| `usage.json` | `usage.rs` | Em `app_local_data_dir`, modo 0600 (spec 33). `version` 1 e segundos por dia local (`num_days_from_ce`) e `id` do serviço, só dos últimos 7 dias. Grava a cada 5 min se mudou e ao sair. Ilegível, maior que 256 KB ou de versão mais nova: começa vazio. Lock próprio, nunca junto do `AppState`. Poda os dias vencidos ao gravar, mesmo com a opção desligada. Sai a conta removida, com dados apagados ou que não volta no backup restaurado; "Apagar histórico" e "Esqueci o PIN" apagam o arquivo e a sobra `usage.tmp-papeo`. Fora do backup e da sincronização |
| `mail-cache/<id>.json` | `mail_cache.rs` | Em `app_local_data_dir`, cifrado com chave própria e gravação privada. Leitura do JSON antigo válida só para o dono, com migração na abertura (specs 27 e 62). `version` 1 e `account` (`usuário@servidor:porta`): de outra versão, de outra conta ou ilegível é ignorado e regravado. Pastas (com o número de não lidas da última rodada, `unseen`, opcional; spec 40) e as 50 mais novas (sem busca) de até 8 pastas usadas há pouco, para o leitor abrir na hora; com "Agrupar em conversas", cada mensagem leva também `messageId`, `inReplyTo`, `references` (até 40) e `thread` (`X-GM-THRID`), todos opcionais e omitidos quando vazios (arquivo antigo lê sem eles e fica plano até a lista nova); cada lista guarda a UIDVALIDITY (`validity`, opcional): a tela manda a geração da lista em cada ação por UID e, se a pasta mudou (ou a lista é de antes do campo), a lista daquela pasta sai do arquivo (`drop_list`) e a tela recarrega (spec 09, R15). Sai com `mail::forget`. Fora do backup e da sincronização |
| `recent-docs.json` | `docs.rs` | Documentos recentes do editor e do leitor de PDF (spec 35 R30, R31; spec 36 R11; o tipo vem da extensão): lista `{path, at}` (caminho absoluto, segundos Unix), até 20, o mais novo primeiro, gravada inteira com `write_atomic` sob o lock próprio da lista (nunca junto do `AppState`). Ilegível: começa vazia. Entra ao abrir ou salvar arquivo do disco no editor; anexos não entram. "Esqueci o PIN" apaga. Fora do backup e da sincronização |
| `cloud-work/<id>/<nome>` | `cloud_work.rs` | Em `app_local_data_dir` (pasta 0700 no macOS). Cópias de trabalho de arquivos do Nextcloud abertos para editar (spec 51 R18, R29): só enquanto a janela existe; apagadas ao fechar (depois do envio em curso), em "Esqueci o PIN" (as janelas fecham) e, as sobras, ao abrir o app. Nunca no backup nem na sincronização |
| `pdf-positions.json` | `pdf_positions.rs` | Posição de leitura do leitor de PDF (spec 36 R9): mapa caminho → `{page, zoom, at}` (página base 0, zoom de 0,25 a 8, segundos Unix), até 200 arquivos (os de uso mais antigo saem), gravado inteiro com `write_atomic` sob o lock próprio. Ilegível: vazio; entrada com zoom fora da faixa é descartada. Só neste computador: fora do backup e da sincronização; apagado por "Esqueci o PIN" |
| `signatures.bin` | `pdf_signatures.rs` | Assinaturas visuais guardadas do editor de PDF (spec 37 R18), na pasta local do app: JSON `{nonce, data}` (base64) do XChaCha20-Poly1305 (`papeo_core::sync::seal`, dados associados `papeo/pdf-signatures/v1`) sobre `{version, items: [{id, mark}]}`, até 5, a mais nova primeiro; imagem até 2 MB em base64. Chave aleatória de 32 bytes no cofre de senhas (`secrets`, id `pdf-signatures`), criada na primeira gravação. Sem arquivo: lista vazia; arquivo que não abre (chave ausente ou ilegível no cofre, conteúdo estragado): `signaturesUnreadable` e nada é gravado por cima, até a pessoa apagar as guardadas (`pdf_signature_delete` com `id` nulo); item inválido é descartado na leitura (a imagem é decodificada só ao guardar). No macOS a chave fica num arquivo 0600 da mesma pasta: a cifra protege a cópia isolada do `signatures.bin`, não quem lê a pasta inteira. Gravado com `write_private` (0600) sob lock próprio; lista vazia apaga o arquivo. Só neste computador: fora do backup e da sincronização; "Esqueci o PIN" apaga o arquivo e a chave |
| `outbox/<id>.json` | `outbox.rs` | Em `app_local_data_dir`. E-mail em espera para desfazer (texto e anexos), modo 0600, cifrado (spec 16, R14): `{v: 1, account, created, sealed}`, com o e-mail em XChaCha20-Poly1305 pela chave `mail-outbox` do cofre (`vault_key.rs`) e dados associados `papeo/mail-outbox/v1/<id>/<conta>/<created>`; só a conta (`svc-…`) e a hora ficam fora da cifra, para a limpeza e o `forget` não dependerem do cofre. Cofre sem resposta: o envio segue só na memória, sem arquivo (R15). Ao abrir, arquivo em texto da versão anterior é regravado cifrado (sem a chave, fica para a próxima abertura) e cifrado que não abre com a chave atual sai (R16). Apagado quando o envio dá certo ou quando o e-mail volta ao editor (`mail_unsent_taken`); desfeito ou com falha fica até lá. Ao abrir, só sobra com mais de 30 dias ou de conteúdo inválido é apagada (nunca por conta nem por falha de leitura: a configuração pode ter vindo dos padrões). A de uma conta sai em `mail::forget` (conta removida, sem o IMAP, dados apagados); "Esqueci o PIN" apaga a pasta inteira e a chave (`outbox::forget_all`, inclusive órfãos e ilegíveis). Gravações da fila conferem, sob o lock da fila, que a entrada ainda está nela (`write_live`): nada volta depois de um `forget` (spec 16, R13). Nunca é enviado sozinho depois de reabrir. A espera (agendados) fica na memória do backend: `mail_send_waiting` e o evento `papeo://mail-outbox`. Fora do backup |
| `mail-offline/<id>/` | `mail_offline.rs` | Em `app_local_data_dir`, arquivos 0600 (spec 42), só com "Ler e-mail sem rede" ligado. `index.bin` (índice da conta: `version` 1, `account` `usuário@servidor:porta`, entradas com pasta, UIDVALIDITY, UID, nome do arquivo, tamanhos, `savedAt`, `readAt`, `opened` (falso: adiantada e nunca aberta; ausente lê verdadeiro), `date` (data da mensagem; ausente 0) e anexos guardados com nome, tamanho e SHA-256), `<nome>.bin` por mensagem (`StoredMessage`: a `MessageView` já limpa, com `sanitizerVersion`) e `<nome>-<n>.bin` por anexo (até 10 MB; 2 MB no adiantamento). Tudo cifrado com XChaCha20-Poly1305 (`papeo_core::sync::seal`, dados associados `papeo/mail-offline/v1`) e chave aleatória no cofre (`mail-offline`; arquivo 0600 no macOS, Gerenciador de Credenciais no Windows). `nome` = 16 bytes aleatórios em hex, mantido ao guardar a mesma mensagem de novo; só o índice cifrado liga nome e mensagem (o nome da primeira versão, SHA-256 sem chave de pasta, geração e UID, ligável à lista da spec 27: entrada com ele sai na primeira leitura). Opção e conta conferidas sob o lock a cada leitura e gravação (desligar não é desfeito por gravação a caminho; desligada, nada é mostrado); cofre sem resposta: nada é lido, gravado nem apagado. Usuário, servidor ou porta trocados: a pasta da conta sai (`forget_if_moved`). Cota escolhida (spec 49, `Settings.mail_offline_quota`): por conta ou total para todas (anexos incluídos, tamanho cifrado), teto interno de 10.000 mensagens por conta, 2 MB por mensagem; ao passar, saem primeiro as adiantadas nunca abertas (data mais antiga) e depois as abertas lidas há mais tempo, entre todas as contas no modo total (`trim` lê os índices de todas sob o mesmo lock); a que acabou de ser aberta nunca sai por ela mesma. O adiantamento nunca tira nada: para quando a próxima não cabe. Sem expiração por idade. Com menos de 1 GB livre no disco (`sysinfo::Disks`, lido no máximo a cada 30 s), nada é guardado. Índice ilegível, de outra conta ou de outro formato: a pasta da conta é apagada antes de recomeçar; mensagem que não abre (chave, cifra, versão, conta, geração) sai. A geração da pasta mudou ou a lista nova não trouxe uma guardada da faixa dela: sai. Sai com `mail::forget`, "Apagar mensagens guardadas" e ao desligar a opção (todas as contas); "Esqueci o PIN" apaga a pasta e a chave (`mail_offline::forget_all`). Fora do backup e da sincronização |
| `scheduled/<id>.json` | `scheduled.rs` | Em `app_local_data_dir`, modo 0600 (spec 41), cifrado com XChaCha20-Poly1305 (dados associados `papeo/mail-scheduled/v1`, chave `mail-scheduled` no cofre por `vault_key.rs`); arquivo em texto da primeira versão é lido e regravado cifrado; cofre sem resposta adia a leitura da pasta para o laço seguinte. E-mail agendado: `account`, `from` (usuário, servidor e porta ao agendar), `draft` (com `draftToken`), `at` (segundos Unix UTC), `created`, `sending`, `state` (`waiting`, `sending`, `late`, `maybeSent`, `failed`, `accountChanged`) e `error`, com `serde(default)` nos opcionais. Lido inteiro ao abrir (marca `sending` que sobrou vira `maybeSent`; gravação pela metade sai); nunca apagado por idade. Apagado no envio, no cancelar, no editar e no "Enviar agora"; a conta sai em `mail::forget`, tudo e a chave em "Esqueci o PIN" (`scheduled::forget_all`); `forget` de uma conta só apaga os arquivos (e sobras `.tmp-papeo`) dela. Gravações conferem, sob o lock da fila, que o item ainda está nela. Fora do backup e da sincronização |

**Regra de compatibilidade:** todo campo novo precisa de `serde(default)` e
de um teste que leia o arquivo antigo. Um **valor novo de enum** (por
exemplo, um `ServiceKind` novo) não é lido por versões anteriores: em
`services.json`, quem volta de versão não vê aquele serviço (ou as
configurações, se o valor estiver nelas), e o arquivo da versão nova não é
gravado por cima: o que mudar nessa sessão fica em `services.sessao.json`. Gravação atômica (`store::write_atomic`): temporário
oculto e único ao lado do destino (`.<nome>.<aleatório>.tmp-papeo`),
removido se a gravação falhar.

## 7. Interfaces

### 7.1 Comandos e ACL

Os 347 comandos estão em `COMMANDS` (`src-tauri/build.rs`) e em
`generate_handler!` (`lib.rs`). As duas listas são mantidas à mão. Cada
janela só chama o que sua capability libera:

| Capability | Webviews | Comandos |
|---|---|---|
| `default` | `ui`, `rd-*` (leitor em janela separada, spec 32), `mc-*` (editor de e-mail em janela, spec 38: `mail_compose_start`, `mail_compose_dirty` e `mail_compose_close` agem só na janela que chama), `mv-*` (mensagem de e-mail em janela, spec 55: `mail_view_start` entrega a mensagem só à janela que chama, uma vez; `mail_view_print` só vale em janela `mv-*`) | quase todos os da interface; `mail_receipt` (spec 56: confirmação de leitura, recusado com o app bloqueado; para onde ela vai sai do cabeçalho relido no servidor, nunca de um argumento); `diagnostic_report` e `diagnostic_save` (spec 48) só aqui, recusados com o app bloqueado; `mail_search_global` (spec 47: `UID SEARCH` na Caixa de Entrada e nos Enviados, até 5 por pasta, no máximo 2 ao mesmo tempo, só com o vigia da conta conectado, sem gravar lista nem endereços) e `mail_reveal` (abre o leitor na mensagem achada: emite `papeo://mail-reveal` com a pasta); WhatsApp pelo leitor (spec 52): `wa_state`, `wa_link` (QR ou, com `phone`, código de 8 letras), `wa_link_cancel`, `wa_unlink`, `wa_use_site`, `wa_chats`, `wa_messages` (50 por pedido, `before` = id; depois das guardadas, as antigas na memória), `wa_older` (spec 54: pede ao celular as 50 anteriores à mais antiga guardada; a resposta chega por `papeo://wa-older`), `wa_keep_more` (guardar até 10.000 mensagens da conversa), `wa_open` (conversa à vista), `wa_read`, `wa_send` (`quote` = id da citada; `mentions` = JIDs citados como "@número" no texto, até 64), `wa_media` (`view`/`save`/`data`, até 100 MB; `data` só áudio, figurinha, foto e vídeo até 16 MB), `wa_upload` (caminho do diálogo, até 100 MB; foto ou documento), `wa_upload_bytes` (corpo cru: 4 bytes com o tamanho do cabeçalho JSON — conta, conversa, nome, legenda, citada, `voice` —, do tamanho da maior legenda escapada, e o arquivo, até 100 MB; voz em WebM/Opus vira Ogg/Opus), `wa_typing` (digitando, gravando, parou), `wa_active` (disponível só com conversa aberta e janela à vista e em foco), `wa_poll_vote` (opções da enquete, no máximo as permitidas; sem opções tira o voto), `wa_search` (mensagens guardadas, até 50), `wa_chat_info` (recado ou descrição, participantes com administradores, bloqueio, se ainda participa, mídia, documentos e links guardados; `partial` sem conexão), `wa_block`, `wa_leave_group`, `wa_poll_create` (pergunta até 255, 2 a 12 opções até 100, sem repetir), `wa_profile` e `wa_profile_set` (nome até 25, recado até 139, tirar a foto; o nome sai numa presença e, sem conversa à vista, o Papeo volta a "indisponível"), `wa_photo_bytes` (corpo cru como `wa_upload_bytes`: JPEG até 1 MB do perfil ou do grupo), `wa_chat_set` (nome até 100, descrição até 2048, só administradores enviam ou editam, aprovar quem entra, tirar a foto do grupo; temporárias 0, 24 h, 7 ou 90 dias em qualquer conversa), `wa_group_create` e `wa_group_members` (adicionar, remover, promover, rebaixar, aprovar, recusar; 1 a 256 pessoas por número ou LID; devolve quem falhou com o código), `wa_group_invite` (link; `reset` troca), `wa_group_requests` e `wa_group_join` (prévia pelo link ou entrar; com aprovação, fica pendente), `wa_react` (emoji vazio tira), `wa_avatar` (`data:` da prévia ou nada), `wa_chat_action` (organizar: `archive`, `pin` até 3, `lock` só com PIN do Papeo ou autenticação do sistema, `read`, `mute` 1 h a 1 ano ou sempre, `unmute`, `delete`, `clear`; `remind` só neste computador), `wa_msg_action` (`edit` até 15 min, `revoke` até 2 dias, só a própria; `delete` para mim; `star`), `wa_labels`, `wa_label_set`, `wa_label_remove`, `wa_label_stored` e `wa_label_audio` (spec 57: etiquetas em mensagens, só neste computador e também sem conexão; a lista não traz as de conversa trancada com "Trancadas" fechada; `wa_label_stored` diz se a mensagem ainda está guardada na conversa; `wa_label_audio` devolve em `data:` a cópia guardada do áudio), `wa_forward` (1 a 5 conversas, a mídia vai do mesmo arquivo do servidor), `wa_new_chat` (número que tem WhatsApp), `wa_locked` (contagem, não lidas e segundos até fechar) e `wa_locked_open` ("Trancadas": PIN do Papeo ou sistema, aberta por 10 min, fecha no bloqueio e no prazo, avisando a tela); status (etapa 7): `wa_statuses` (por contato, não vistos primeiro, e os meus com quem viu), `wa_status_seen` (avisa quem postou, uma vez), `wa_status_media` (`data:` de foto ou vídeo até 16 MB), `wa_status_audience` (modo e quantas pessoas, ou por que não dá), `wa_status_post` (corpo cru como `wa_upload_bytes` com `post` e o tamanho da miniatura JPEG, até 64 KB, antes da mídia: texto até 700 com uma das 8 cores, foto JPEG ou vídeo MP4 até 16 MB e 60 s, legenda até 700; destinatários recalculados na hora) e `wa_status_delete` (só os publicados pelo Papeo); canais: `wa_channels`, `wa_channel_messages` (30 por pedido, `before` = `serverId`; nada gravado), `wa_channel_watch` (`on`: escuta ao vivo renovada antes de vencer; fechar só vale para o canal escutado), `wa_channel_act` (`react`, emoji vazio tira; `vote`, sem opções tira; `follow`, `unfollow`, `mute`), `wa_channel_preview` (link `whatsapp.com/channel/…`), `wa_channel_media` (`data:` da foto ou vídeo da publicação, até 16 MB) e `wa_channel_picture` (foto do canal, `https` só de `*.whatsapp.net` ou `*.cdninstagram.com`, no cache das fotos de perfil); comunidades: `wa_communities`, `wa_community_groups` (avisos primeiro) e `wa_community_join` (devolve a conversa, ou nada com aprovação pendente ou conversa trancada); todos recusados com o app bloqueado e em conta fora do leitor; conversa trancada com "Trancadas" fechada é recusada em todos. Chamadas (spec 53): `wa_calls` (as que tocam em todas as contas e a em curso; bloqueado, só a em curso, sem nome nem conversa), `wa_call_accept` (voz individual que toca) e `wa_call_start` (conversa individual destrancada), com o `Channel` do som da outra pessoa, só na janela `ui`, recusados bloqueado; `wa_call_reject`; `wa_call_end` e `wa_call_mute` (também bloqueado); `wa_call_mic` (corpo cru, só na `ui`: 1 a 8 blocos de 1920 bytes, `i16` little-endian; sem chamada, ignora) |
| `popover` | `popover` | `get_state`, `send_reply`, `show_app`, `hide_popover`, `set_dnd`, `lock_now`, `get_organizer`, `set_task_done`, `show_task`, `reply_later` |
| `services` | `svc-*` (remoto `http(s)://*`) | **só** `service_notify` e `service_status` |
| `preview` | `preview-bar` | `preview_state`, `preview_open_browser`, `preview_close` |
| `attachment` | `attachment-bar` | `attachment_state`, `attachment_save`, `attachment_open_app`, `attachment_reveal`, `attachment_close`, `attachment_edit` (planilha no editor, spec 35), `attachment_writer` (documento do Word no editor, spec 50 R19), `attachment_pdf` (PDF no leitor, spec 36 R12: bytes só na memória, cópia com a marca de internet; "Esqueci o PIN" fecha) |
| `docs` | `docs-*` (camada da tela Documentos, spec 35 R29) | `cloud_accounts` (spec 51: só para mostrar o cartão "Abrir do Nextcloud", que pede a tela Arquivos à `ui` pelo evento `papeo://show-files`), `docs_open` ("Abrir do computador…": um diálogo para `.xlsx`, `.csv`, `.docx` e `.pdf`; o editor sai da extensão, como no soltar), `docs_recent`, `docs_forget`, `docs_clear`, `docs_reveal`, `docs_ready`, `sheet_new`, `sheet_open`, `writer_new`, `writer_open` (spec 50 R1, R2), `pdf_open` (spec 36 R11), `pdf_merge` (spec 37 R26: diálogo do sistema; `mergeFew`, `mergeMany`; spec 46 R20: arquivo com senha devolve `mergePassword:<nome>`/`mergeWrongPassword:<nome>` e a chamada com `password` continua com os mesmos arquivos, `cancel` desiste; senha sem pedido à espera, depois de cancelar, bloquear o app ou começar outro "Juntar": `mergeExpired`; resultado sem proteção) |
| `sheets` | `sheet-*` (editor de planilhas, spec 35) | os `sheet_*` do próprio documento (o rótulo da webview identifica o documento; nenhum recebe caminho), menos `sheet_new` e `sheet_open`, que ficam na `default`; `cloud_work_info`, `cloud_work_retry`, `cloud_work_copy`, `cloud_work_discard`, `cloud_work_stay` (spec 51; também na `pdf` e na `writer`; o rótulo identifica a janela) |
| `pdf` | `pdf-*` (leitor de PDF, spec 36) | `pdf_meta` (com `locked` e `protection`: algoritmo, revisão, permissões do `/P`, se foi liberado como dono e `upgradeBlocked` quando "Atualizar para AES-256" não dá; nunca a senha; `protectedSources` no resultado de "Juntar" com arquivo que pedia senha), `pdf_unlock(password)` (senha de abertura da janela bloqueada; `wrongPassword`, `encryptedUnsupported`), `pdf_unlock_owner(password)` ("Desbloquear permissões…"; `notOwner`), `pdf_text`, `pdf_find` (lotes de 25 páginas; `next` continua), `pdf_outline`, `pdf_links`, `pdf_open_link` (relê o link pelo trabalhador; só `http`/`https`/`mailto`, pelo `webviews::open_link` das contas), `pdf_position`, `pdf_print` (impressão da webview), `pdf_save_copy` (diálogo do sistema; cópia por temporário e troca do arquivo do disco), `pdf_edit`, `pdf_undo`, `pdf_redo` (spec 37: uma operação validada no trabalhador; erro não muda a lista), `pdf_save` (`force` depois de `changedOnDisk`; `needsSaveAs` no anexo), `pdf_save_as` (diálogo do sistema; `exists`, `openElsewhere`; `flatten` grava cópia com o formulário achatado e a janela continua no documento dela; `protect` escolhe a proteção da cópia, spec 46: `keep`, `none`, `upgrade` ou `new` com senhas e permissões, sempre AES-256 R6; trocar exige o documento liberado como dono, `ownerRequired`; `upgradePassword`/`upgradeSamePassword` quando a atualização não dá; só a troca de fato refaz o trabalhador e o histórico), `pdf_cancel_close`, `pdf_annots` (anotações da página, com a posição bruta e o tipo refeito quando possível), `pdf_fields` (campos de formulário da página: nome completo, tipo, valor, opções, widgets na tela), `pdf_text_runs` (trechos de texto da página do original com as trocas da lista, com motivo de recusa e cor de fundo, spec 37 R21–R22), `pdf_insert_from` (diálogo do sistema; as páginas do PDF escolhido entram como operação `insertPages`, spec 37 R25; `sourceTooLarge`; arquivo com senha: `sourceEncrypted`/`sourceWrongPassword` e a chamada com `password` usa o mesmo arquivo), `pdf_extract` (páginas do documento mostrado num PDF novo pelo diálogo do sistema; a janela continua no documento dela; `protect` como no `pdf_save_as`), `pdf_author`/`pdf_set_author` (autor padrão das anotações), `pdf_signatures`/`pdf_signature_save`/`pdf_signature_delete` (assinaturas guardadas, spec 37 R18: `full`, `badSignature`, `signatureTooLarge`, `signaturesUnreadable`; excluir com `id` nulo apaga todas), `pdf_close` (`discard`; com alteração não salva emite `pdf-ask-close` em vez de fechar; o rótulo da webview identifica o documento; nenhum recebe caminho nem endereço) |
| `writer` | `writer-*` (documentos de texto, spec 50) | `writer_meta`, `writer_doc` (o documento como foi aberto: blocos, formatações sem repetição em `fmts`, cabeçalho e rodapé da primeira seção, notas, comentários, estilos, links só como texto, nome dos inícios de marcador para os links internos, seções), `writer_image` (bytes de uma imagem ligada por relação de imagem ou inserida na sessão), `writer_open_link` (só `http`/`https`/`mailto`, R21), `writer_edit` (sai do modo leitura do anexo), `writer_save_download`, `writer_open_app` (anexo visto, R19), `writer_apply` (corpo inteiro como edição; inválida: `badEdit:<motivo>`, nada muda), `writer_pick_image` (diálogo do sistema; `notImage`, `imageTooLarge`), `writer_fonts` (famílias das fontes instaladas, lidas uma vez por execução), `writer_export_pdf` (diálogo do sistema; o documento como está na tela, paginado no crate fora da thread principal e do lock da sessão, gravado por temporário e troca; nome sem a extensão ganha `.pdf` e, se esse já existe, `exists`; `pdfFont`), `writer_open_export` (abre no leitor só o último PDF exportado pela janela), `writer_print` (o mesmo PDF aberto no leitor só na memória, de onde vai à impressão), `writer_save` (`force` depois de `changedOnDisk`, R17), `writer_save_as` (nome sem a extensão ganha `.docx`; se esse já existe, `exists`), `writer_close` (`discard`; com mudança emite `writer-ask-close`), `writer_cancel_close`; `writer_new` e `writer_open` ficam na `default` e na `docs`. O rótulo da webview identifica o documento; nenhum comando recebe caminho |

`tests/capabilities.test.mjs` confere que todo comando chamado em `api.ts`
(`api`, `syncApi`, `sheetApi`, `pdfApi` e `writerApi`) está liberado na capability da janela que o
usa.

Comando novo: entra em `COMMANDS`, no `generate_handler!`, na capability
certa, em `api.ts` e em `devMock.ts`.

Transcrição de áudio (spec 58), todos na `default`: `speech_state`,
`speech_download(model)` (só os modelos do catálogo; recusado com o app
bloqueado), `speech_download_cancel`, `speech_remove`,
`wa_transcribe(id, chat, msg)` (as mesmas guardas de `wa_media`; o idioma
é o do app, não vem da tela) e `wa_transcribe_cancel` (só a transcrição
do WhatsApp). Spec 59: `talk_transcribe(id, path, ticket)` (arquivo de uma
mensagem do Talk, baixado pelo WebDAV para a memória, com as guardas de
`talk_file`), `mail_transcribe(id, folder, uid, index, validity, ticket)`
(anexo guardado ou do servidor, como `mail_preview_attachment`) e
`transcribe_cancel(ticket)`. O dono de cada pedido é o rótulo da janela
que chamou (lido da chamada) mais o `ticket` que ela escolheu: só esse par
cancela o pedido, mesmo antes de ele começar. Spec 60: `talk_labels(id)`,
`talk_label_set(id, room, roomName, name, note, msg)` e
`talk_label_remove(id, room, msg)` devolvem a lista inteira das etiquetas
da conta do Talk; a cópia da mensagem (`msg`) vem da tela e o backend
impõe o formato (token da conversa, número da mensagem) e os limites; numa
etiqueta que já existe só mudam o nome e a anotação.

### 7.2 Eventos (backend → interface)

| Evento | Conteúdo |
|---|---|
| `papeo://state` | `Snapshot` completo ou `{baseRev, rev, changes}` para a interface, leitores destacados e popover visível. O delta exige a revisão exata. Em lacunas a UI consulta `get_state`. Bloqueio e desbloqueio sempre enviam o estado completo. |
| `papeo://organizer` | tarefas e contatos |
| `papeo://command` | ação pedida pelo menu, pela bandeja ou por uma notificação (ir para, buscar…) |
| `papeo://download` | andamento de download |
| `papeo://sync` | estado da sincronização |
| `papeo://mail-reveal` | abrir um e-mail no leitor a partir de um aviso (`uid` e `validity` da Caixa de Entrada em que o vigia o viu) ou da busca global (`mail_reveal`, spec 47: também `folder`, a pasta em que foi achado; geração diferente procura pelo assunto) |
| `papeo://mail-send` | fim de um envio em espera: enviado, ou o erro com o e-mail de volta |
| `papeo://mail-outbox` | a espera de envios da conta mudou (`{id}`): as janelas da conta releem `mail_send_waiting` |
| `papeo://mail-scheduled` | a fila de envios agendados da conta mudou (`{id}`, spec 41): a `ui` e o leitor separado da conta releem `mail_scheduled` |
| `papeo://talk-login` | fim do Login Flow v2 do Talk (`{id, ok, error}`) |
| `papeo://cloud-transfer` | progresso de um envio ao Nextcloud (`{transfer, sent, total}`, spec 51) |
| `papeo://cloud-saved` | estado do envio de uma cópia de trabalho mudou (`{info}`, spec 51 etapa 3), só para as janelas `sheet-*`, `writer-*` e `pdf-*`; cada uma relê `cloud_work_info` |
| `papeo://cloud-unsent` | só para a janela do editor: fechar com a última gravação fora do Nextcloud (R21) |
| `papeo://talk-reveal` | abrir uma conversa do Talk no leitor a partir de um aviso (`{id, token}`) |
| `papeo://talk-rooms` | Salas alteradas e reenvio periódico (`{id, owner, rooms}`), para a `ui` e o leitor separado da conta, com geração atual e janela desbloqueada (spec 62) |
| `papeo://central-changed` | Só o id do serviço. A interface e o leitor correspondente consultam novamente os registros permitidos e os prazos. |
| `papeo://wa-state` | situação da vinculação do WhatsApp no leitor (`{id, link}`: fase, QR como `data:image/svg+xml;base64` para um `<img>`, código, expirado, desvinculado pelo celular, erro) |
| `papeo://wa-chats` | a lista de conversas do WhatsApp mudou (`{id}`): a tela relê `wa_chats` |
| `papeo://wa-message` | mensagem nova ou alterada numa conversa (`{id, chat, msg}`), só desbloqueado |
| `papeo://wa-older` | o celular respondeu ao pedido de mensagens antigas (`{id, chat, added, received, noMore}`, spec 54; `received` = o lote todo); só desbloqueado e nunca de conversa trancada com "Trancadas" fechada; a tela relê `wa_messages` |
| `papeo://wa-reveal` | abrir uma conversa do WhatsApp no leitor a partir de um aviso ou das recentes (`{id, chat}`) |
| `papeo://wa-removed` | mensagem apagada só para mim, aqui ou noutro aparelho (`{id, chat, msg}`) |
| `papeo://wa-labels` | as etiquetas da conta mudaram (`{id}`, spec 57): a tela pede `wa_labels` de novo; só o id vai no evento, também para conversa trancada |
| `papeo://wa-transcribe` | transcrição de um áudio (spec 58): o andamento (`{id, chat, msg, done, total}`: trechos feitos e total, zeros enquanto o áudio é buscado; de conversa trancada, só com "Trancadas" aberta) e o fim (`{id, end: true}`, qualquer que seja o desfecho); o texto chega pelo `papeo://wa-message` e, na etiqueta, pelo `papeo://wa-labels` |
| `papeo://transcribe` | transcrição pedida no Talk ou no e-mail (spec 59), emitido para a janela que chamou: `{ticket, done, total}` (zeros enquanto o arquivo é buscado) e, no fim, `{ticket, end: true}`; quem ouve separa o seu pedido pelo número |
| `papeo://speech` | modelos de transcrição (spec 58), só para a `ui`: catálogo, o instalado, download em andamento (bytes feitos e total, no máximo a cada 400 ms) ou parado, último erro e se há transcrição em curso |
| `papeo://wa-cleared` | conversa limpa noutro aparelho (`{id, chat}`): a tela relê as mensagens |
| `papeo://wa-group` | grupo mudou por outra pessoa (`{id, chat}`): nome, descrição, temporárias, configurações ou participantes; a tela recarrega os dados abertos; nunca de trancada com "Trancadas" fechada |
| `papeo://wa-status` | status mudaram (`{id}`): chegou, apagado pelo autor, visto por alguém, publicado ou apagado aqui; a tela relê `wa_statuses` |
| `papeo://wa-channel` | só do canal escutado (`wa_channel_watch`): publicação nova (`{id, channel, kind: "post", post}`) ou contagens novas (`{id, channel, kind: "counts", serverId, counts, pollCounts?}`) |
| `papeo://wa-call` | chamadas mudaram (`{id}`; da em curso, `{id, call, state}`), só para a janela `ui`: a tela relê `wa_calls` |
| `papeo://wa-presence` | presença na conversa (`{id, chat, typing?, sender?, senderName?, online?, lastSeen?}`): digitando, gravando, parou, online e visto por último; nunca de trancada com "Trancadas" fechada |
| `papeo://preview`, `papeo://attachment` | estado das janelas de prévia e anexo |
| `sheet-ask-close` | pede à janela de planilha a pergunta Salvar/Descartar/Cancelar (fechar ou sair com mudanças; spec 35 R15) |
| `writer-ask-close` | o mesmo para a janela de documento de texto (spec 50 R16) |
| `papeo://docs` | a lista de documentos recentes mudou (`ui` e camada `docs-*`): a tela Documentos e o cartão do Início releem `docs_recent` |
| `papeo://docs-drag` | arquivo arrastado por cima da camada `docs-*` (`true`/`false`), para realçar |
| `papeo://show-files` | emitido pela tela Documentos (inclusive a camada `docs-*`) no cartão "Abrir do Nextcloud": a `ui` abre a tela Arquivos (spec 51, R2). Sem dados; só navega |
| `papeo://cloud-accounts` | emitido pela `ui` quando uma conta Nextcloud entra ou sai: a tela Documentos (inclusive a camada `docs-*`, que fica viva escondida e não recebe o estado) relê `cloud_accounts` para mostrar ou esconder "Abrir do Nextcloud". Sem dados |
| `sheet-error` | código de erro fora de um comando (arquivo arrastado que não abriu) |

### 7.3 Protocolo com os sites (`notification_shim.js`)

O shim substitui `window.Notification`, `permissions.query`,
`ServiceWorkerRegistration.showNotification` e `window.open`, observa
`getUserMedia` e embrulha o `AudioContext` para suspender o áudio parado
(spec 12, R8). Ele envia:

- `service_notify {title, body, silent}`, um por notificação do site;
- `service_status {loggedOut, media, draft, chat, list, unread, probes, focus}`: sinal de
  vida a cada 20 s, mudança conferida a cada 5 s, troca de conversa com
  espera de 400 ms, ao carregar e nas mudanças de visibilidade. `probes` é o
  diagnóstico dos sites (spec 14): presença (`true`/`false`/`null`) de cada
  ponto de apoio, a partir de 30 s depois da carga e fora da tela de login.
  `focus: true` (só com `loggedOut`) vai quando a página ganha foco: na
  tela dividida, essa metade fica em foco (spec 30).
  `draft` indica somente a presença de texto em um editor em foco ou já
  editado e ainda conectado ao documento. Inibe a instalação automática
  (spec 10, R11), a hibernação e a recarga automáticas (spec 12).
  O conteúdo do rascunho fica na página.

As tabelas de seletores dos mensageiros são indexadas por
`messengerHost()` (domínio do WhatsApp/Telegram, ou `slack`/`teams` quando
`SITE_REPLY_READY` os liga, spec 43).

E expõe ao backend (`eval`): `__papeoOpenChat`, `__papeoReply`,
`__papeoReplyStatus` e `__papeoReplyCancel`. Para o `voice_enhance.js`, expõe
`__papeoAudioKeep(ctx)`, que impede a suspensão do contexto da limpeza.

O site é reconhecido pelo domínio. O Roundcube é a exceção: é reconhecido
pela própria página (`window.rcmail`). Os **seletores de DOM** por site
(lista, cabeçalho da conversa, campo de texto, botão Enviar, busca, telas de
login) são a parte mais frágil do sistema: quando o site muda, o recurso
falha em silêncio (ver §14). O diagnóstico dos sites
(`papeo_core::probes`, `Health.probes`) acompanha esses pontos: um ponto
ausente há 10 min esconde "Responder" da conta e, no modo de diagnóstico,
mostra um aviso na barra do topo.

### 7.4 Redes externas

| Destino | Módulo | Autenticação |
|---|---|---|
| Sites dos serviços | webviews | sessão do próprio site |
| IMAP (993 TLS ou 143 STARTTLS obrigatório) | `mail.rs`, `mailbox.rs` | senha ou XOAUTH2 (Microsoft) |
| SMTP (465 TLS ou 587 STARTTLS) | `mailbox.rs` | senha ou XOAUTH2 (`SMTP.Send`) |
| `login.microsoftonline.com` | `microsoft.rs` | OAuth com PKCE S256 + `state`, volta em `localhost` |
| `accounts.google.com`, `googleapis.com` | `drive.rs` | OAuth com PKCE + `state`, escopo `drive.appdata` |
| GitHub Releases (`latest.json`) | `updater.rs` | pacote assinado (minisign, chave pública no `tauri.conf.json`) |
| Nextcloud da pessoa (`https:` só) | `talk.rs` | Login Flow v2 no navegador → senha de app (Basic, `OCS-APIRequest`); revogada ao desconectar ou remover. Links e compartilhar na conversa (spec 51, `cloud_share.rs`): OCS `files_sharing` e `cloud/capabilities`. Arquivos (spec 51, `cloud.rs`): WebDAV `PROPFIND`/`REPORT`/`SEARCH`/`GET`/`PUT`/`MKCOL`/`MOVE`/`COPY`/`DELETE` em `/remote.php/dav/` (envio em partes em `uploads/`), compartilhados comigo pela OCS `files_sharing`, miniaturas em `/index.php/core/preview` |
| Cliente oficial do Nextcloud (só leitura) | `cloud.rs` | `nextcloud.cfg` (`%APPDATA%\Nextcloud\` no Windows, `~/Library/Preferences/Nextcloud/` no macOS), até 1 MB: contas (`url`, `dav_user`) e pastas (`localPath`, `targetPath`); nada é gravado |
| `huggingface.co` (e o servidor de arquivos grandes para onde ele redireciona) | `speech.rs` | nenhuma; só quando a pessoa clica em baixar um modelo de transcrição (spec 58). `https:` só, endereço e revisão fixos no catálogo, tamanho e SHA-256 conferidos antes de valer; vai o IP e `Papeo/<versão>` no `User-Agent` |
| Servidores do WhatsApp | `papeo-whatsapp` (biblioteca `whatsapp-rust`) | aparelho vinculado (chaves em `wa.db`); chamadas (spec 53): UDP com DTLS/SCTP até os servidores de mídia que a oferta indica |

## 8. Fluxos principais

### 8.1 Abertura

1. `setup` lê `services.json` (`load_guarded`) e `organizer.json`, cria o
   `AppState` e a janela `main` com a webview `ui`. A janela é escondida
   quando o autostart passa `--hidden` com `start_hidden`.
2. Inicia os subsistemas: WebCrypto (macOS), contas escolhidas por
   `economy::restore_ids` (fixas primeiro, intervalo de 0,5 a 3 s), bloqueio,
   limpeza de anexos, remoção pendente de sessões, sincronização, segredos,
   vigias de e-mail, leitor, notificações, bandeja e menu.
3. Começa `spawn_maintenance`.

### 8.2 Posição das webviews

A interface mede a área do conteúdo (`ResizeObserver`) e chama
`set_content_area`. O Rust posiciona ali a webview ativa e manda as outras
para fora da tela (sem fechar). Qualquer modal chama `set_overlay(true)`,
que esconde a webview ativa para o HTML aparecer; popovers da barra lateral
precisam caber nela. Bloqueio e leitor de e-mail também escondem as
webviews (`apply_layout`).

**Tela dividida** (specs 30 e 44): `Inner.split = Split {dir, panes,
ratios}` (só na memória): 2 ou 3 contas em colunas (`columns`) ou linhas
(`rows`); `ratios` é a fração acumulada até cada divisor. Vai no
`Snapshot.split` como `SplitView {dir, panes, ratios, collapsed}`.
`apply_layout` põe cada conta no retângulo de `Split::rects` (divisores de
6 px, faixa de foco de 3 px no alto de cada painel, mínimo de 20% e de
320 px por coluna ou 240 px por linha); sem espaço para isso a divisão
fica recolhida (`collapsed`): só o painel em foco aparece, os outros
continuam "na tela". `src/lib/splitLayout.ts` repete o cálculo para os
divisores e os leitores. `active` é o painel em foco; `Inner::on_screen`
responde "está à vista" (avisos, hibernação, "não responde", não lidas
vistas) para todos os painéis. `Inner::leave_split` tira só o painel da
conta que sai (com 1 painel, fecha). `Inner::split_place` concentra as
regras (máximo de 3, sem repetida, sem separada). Comandos `split_place`
(lado `left|right|top|bottom` ou painel), `split_dir`, `split_ratios`,
`split_close` e, por compatibilidade, `split_open`/`split_ratio`. A
orientação usada por último e as proporções por combinação ficam no
`localStorage` da interface (`papeo.splitLayout`; `papeo.splitRatio`
continua sendo lida e escrita para 2 colunas).

**Janela separada** (spec 32): `Inner.detached` (só na memória),
`detached_focus` e `detached_hidden` (bloqueio). `apply_layout` não mexe
nas contas separadas e esconde ou mostra as janelas delas no bloqueio;
`activate` de uma conta separada traz a janela dela para a frente;
`create_service_webview` entrega a webview nova à janela (`adopt`).
`on_screen` inclui as separadas; `in_main` é só a janela principal; o aviso
da conversa aberta some com a janela principal em foco (`in_main`) ou a
janela separada da conta em foco. Comandos `detach_service`,
`attach_service(id, configure)` (`configure`: a principal abre a
configuração do e-mail por `papeo://command` `mail-setup:<id>`).

### 8.3 Notificação de mensagem

```mermaid
sequenceDiagram
  participant Site as Site (svc-…)
  participant Shim as notification_shim.js
  participant N as notify.rs
  participant Core as papeo-core
  participant OS as Notificação nativa
  Site->>Shim: new Notification(título, corpo)
  Shim->>N: service_notify (rótulo da webview identifica a conta)
  N->>N: página é do próprio site? (same_site)
  N->>N: ≥ 1,5 s desde a última desta conta?
  N->>Core: should_notify (ligado, modo, silenciado, não perturbe)
  N->>Core: notification_text (prévia: tudo, só remetente, nada)
  N->>OS: notifications::show (Responder / Lembrar em 1 h)
  OS-->>N: clique → abre a conversa · resposta → reply.rs
```

Não lidas: pelo título da página (`parse_unread`), ou pelo número que o
shim envia em `service_status` (WhatsApp e e-mail). Depois que o shim
envia um número, o título daquela conta é ignorado.

### 8.4 Resposta rápida

`reply::send` valida a conversa e o texto, recusa com o app bloqueado ou com
uma conta sem resposta rápida, e carrega a webview escondida se for
preciso (até 60 s). Depois confere de novo o bloqueio e `same_site` e
chama `__papeoReply`. Em seguida consulta `__papeoReplyStatus` a cada
400 ms, por até 40 s. Ao desistir, cancela e devolve "incerto" em vez de
tentar de novo, para não mandar a mensagem duas vezes.

O shim nunca escreve por cima de um rascunho, recusa conversa com nome
repetido e confere o nome no cabeçalho antes de enviar.

**Talk pela API** (spec 43): conta Nextcloud com o leitor conectado
(`ServiceKind::replies_by_api`) responde sem página. `notify::deliver`
guarda cada mensagem do vigia nas recentes com a chave `talk:<token>`
(`RecentChat.key`, que vira `RecentView.open`; duas salas de mesmo nome
ficam separadas). `reply::send_talk` acha o token nas recentes (pelo
`open` recebido ou, pelo nome, só se único), confere o bloqueio e
`Inner::can_reply` (vigia em `Ok`), solta o lock e chama
`talk::quick_reply`: `POST chat/{token}` com prazo de 40 s (sem resposta
= "incerto", sem nova tentativa) e depois `chat/{token}/read`. Falhas:
`talk_auth` (reconectar), `talk_down`, `send`, `unsure`.

**Slack e Teams** (spec 43): o shim tem as tabelas deles
(`messengerHost()`, campo de fio recusado com `thread`), mas tudo fica
desligado até medir os seletores em conta real
(`papeo_core::SLACK_TEAMS_MEASURED` e `SITE_REPLY_READY` no shim).

### 8.5 E-mail

- **Webmail:** a conta é um site como os outros. O shim lê o contador e o
  assunto aberto.
- **Vigia IMAP** (`mail.rs`, um thread por conta): IDLE renovado a cada
  5 min, ou `NOOP` a cada 2 min sem IDLE. Espera entre tentativas de 5 s
  até 5 min. Senha recusada espera 1 h. Depois de 3 falhas reabre o site
  (`site_fallback`). Com o IMAP de pé, o site pode hibernar.
- **Leitor** (`mailbox.rs`): uma conexão de leitura por conta, separada do
  vigia. É testada com `NOOP` depois de 30 s parada e fechada depois de
  20 min. E-mail acima de 512 KB com partes abre aos pedaços (spec 28):
  `BODYSTRUCTURE`, cabeçalho de cada parte, texto e imagens do corpo; o
  número de não lidas por pasta (spec 40, `mail_folder_counts`) vem de um
  `LIST ... RETURN (STATUS (UNSEEN))` com `LIST-STATUS` ou de até 12
  `STATUS` em rodízio (3 s por rodada), ao abrir, depois da lista e a cada
  5 min com o leitor à vista, no mínimo 30 s entre rodadas da conta, e pula
  se a conexão de leitura estiver ocupada; no Gmail só com a aba Principal, a Caixa de Entrada usa o
  contador da conta. Com `mail_threads`, o `FETCH` da lista pede também
  `MESSAGE-ID IN-REPLY-TO REFERENCES` (e `X-GM-THRID` no Gmail), e a tela
  agrupa as mensagens carregadas (`src/lib/mail/threads.ts`); o
  anexo baixa a mensagem inteira quando pedido. Filtros (`UNSEEN`,
  `FLAGGED`, anexo) são buscas no servidor; mover e excluir devolvem os
  UIDs do `[COPYUID]` e a UIDVALIDITY do destino (`Moved {uids,
  validity}`) para desfazer. Toda ação por UID (`mail_open`,
  `mail_set_flag`, `mail_move`, `mail_delete`, `mail_save_attachment(s)`,
  `mail_preview_attachment`, `mail_open_draft`, `mail_receipt`, `mail_list`
  com `skip` > 0)
  recebe `validity`, a geração da lista ou mensagem de onde veio; outra
  geração devolve erro começado por `papeo-stale:` e nada é feito (spec 09,
  R15). Rascunho guarda `replyValidity` e `replaces.validity`. O clique no aviso abre pelo UID
  guardado na memória. Ao abrir, mostra as pastas e as mais novas guardadas em
  `mail-cache/` e troca pelas do servidor quando ele responde (spec 27);
  a lista rola sem fim, pedindo `mail_list` a partir de quantas já estão
  na tela (`skip`), sem repetir UID. Ler sem rede (spec 42): com
  `mail_offline`, a mensagem aberta é guardada cifrada depois da resposta
  (num thread, com os anexos de até 10 MB por uma conexão livre) e
  `mail_prefetch(id, skip)` adianta uma página (50) da Caixa de Entrada a
  partir das `skip` mais novas e devolve `{saved, next}`; a tela pede o
  passo seguinte enquanto o leitor está à vista, até a cota encher, o teto,
  o fim da pasta ou o disco (spec 49; `peek`, uma por vez, cedendo a
  qualquer ação da pessoa e parando com o app bloqueado; anexos só de
  mensagem de até ~3,7 MB no servidor e se couberem na cota; o laço fica
  em `papeo_core::prefetch`, com o app atrás de `PrefetchHost`, e é
  testado com o servidor IMAP falso `papeo_core::fake_imap`). Preferências
  mostram o uso diante da cota e o espaço livre (`mail_offline_usage` →
  `{accounts, diskFree}`) e, ao diminuir a cota ou trocar o modo, a prévia
  do que sai (`mail_offline_trim_preview`, sem apagar) antes de
  `set_preferences` aplicar. Erro de conexão do
  leitor chega com a marca `papeo-offline:`; `mail_open` então devolve a
  cópia guardada (`offline`, `savedAt`), a lista guardada fica com o aviso
  e os ícones (`mail_offline_index`) e as ações que mudam o servidor
  ficam desabilitadas; anexo guardado é usado mesmo com rede, conferido
  por tamanho e SHA-256. Encaminhar leva os anexos da original
  (`mail_forward_attachments`: exige a geração; guardados primeiro, os
  outros do servidor, sem baixar a mensagem se o `RFC822.SIZE` passa de
  100 MB;
  sem rede, os não guardados voltam com a razão e aparecem indisponíveis
  no editor). A mensagem abre num quadro isolado, sem scripts e com CSP
  própria. Imagens de fora ficam bloqueadas até "Mostrar imagens".
  Corpo, prévia e assunto passam por `decode_text` (spec 38): UTF-8
  inválido vira Windows-1252, UTF-8 rotulado como Latin fica UTF-8 e o
  HTML sem charset usa o da `<meta>`; o `<body>` do e-mail vira
  `div.papeo-body` com fundo, cor, `style` e `class`.
- **Adiar (spec 68):** só na tela e na central. A mensagem continua na Caixa
  de Entrada do servidor; o leitor a tira da lista enquanto há uma
  pendência `snooze-…` da mesma pasta e UIDVALIDITY.
- **Remetente suspeito (spec 70):** `mail_sender_check` compara nome e
  endereço com os contatos locais; "Conheço este endereço" grava a
  confiança em `mail-contacts.json`. Nada vai para a rede.
- **Editores (spec 38):** em abas no leitor (`MailReader.svelte` mantém
  os editores montados; ler outra mensagem só esconde) ou, com
  `mail_compose = window`, numa janela própria (`compose_window.rs`). O
  editor em aba passa para a janela com o token do rascunho, sem salvar
  de novo.
- **Mensagem em janela e impressão (spec 55):** "Abrir em outra janela",
  dois cliques na lista ou Ctrl+P levam a mensagem já lida a uma janela
  `mv-*` (`mail_view_window`), que monta o mesmo `MailMessage.svelte` em
  modo janela. A página de impressão (`mail/print.ts`: cabeçalho escapado
  e o corpo já limpo numa raiz isolada, para o CSS do e-mail não alcançar
  nem cobrir o cabeçalho) vai num quadro fora da tela, com a mesma CSP do
  corpo e `sandbox="allow-same-origin allow-modals"` (sem scripts; o
  `allow-modals` só deixa o diálogo de imprimir abrir). No Windows
  imprime-se o quadro; no macOS, a janela, com o CSS de impressão
  trocando a tela pelo quadro.
- **Confirmação de leitura (spec 56):** `mail_open` devolve `receiptTo`
  quando a mensagem pede confirmação (`Disposition-Notification-To` com um
  endereço só, simples), ainda não foi respondida (sem a marca `$MDNSent`
  no servidor e fora do registro desta execução), não é da própria pessoa
  e não está em Enviados, Rascunhos ou Spam. O leitor mostra o aviso com o
  endereço e as duas escolhas; nada sai sem o clique. `mail_receipt(id,
  folder, uid, validity, send)` relê o cabeçalho e as marcas no servidor
  (o que a tela mostrava não vale), monta o relatório do RFC 8098
  (`papeo_core::mailbox::receipt_report`: texto legível e
  `message/disposition-notification`, `manual-action/MDN-sent-manually;
  displayed`), envia pelo mesmo caminho do SMTP da conta
  (`mailbox::submit`, sem cópia em Enviados feita pelo Papeo) e marca
  `$MDNSent` (melhor esforço). "Não enviar" só marca. Um registro na
  memória (conta, pasta, geração, UID) reserva a resposta antes do envio:
  dois pedidos não enviam duas, e servidor que não guarda a marca não faz
  o Papeo perguntar de novo até fechar. SMTP sem resposta depois de
  receber a confirmação conta como respondida, com o alerta de que ela
  pode ter saído (não há cópia para conferir); só falha certa solta a
  reserva. O comando devolve nada ou um texto para mostrar (o aviso some
  nos dois casos); erro quer dizer que nada saiu. Cabeçalho repetido e
  mensagem que já é uma confirmação não pedem nada. A cópia guardada sem
  rede não leva o pedido.
- **Confirmação de entrega (spec 61):** com `Draft.delivery`,
  `smtp_deliver` faz um `EHLO` a mais depois do TLS e antes do login para
  ler se o servidor anuncia `DSN` (RFC 3461; o `lettre` não guarda essa
  extensão). Anunciando, a transação é montada em `deliver_tracked`:
  `MAIL FROM` com `RET=HDRS` e `ENVID` (24 hexadecimais ao acaso) e cada
  `RCPT TO` com `NOTIFY=SUCCESS,FAILURE,DELAY` e `ORCPT` (o `lettre` põe
  o valor em `xtext`); as respostas ao `DATA` e ao corpo são conferidas
  pela classe, como no `send` do `lettre`. Servidor que não anuncia, ou
  que recusa o `MAIL` ou um `RCPT` (4xx ou 5xx, antes do `DATA`): `RSET`
  e o envio comum, e `send_checked` avisa numa notificação com o nome da
  conta (`scheduled::notice`) que a mensagem saiu sem o pedido; recusa que
  não era do pedido volta igual do envio comum. Sem resposta à pergunta
  pela extensão, a conexão é refeita sem ela. Sem a opção, os comandos são
  os de antes. As duas fases da spec 41 (dúvida só depois de
  a transação começar) valem igual. Na leitura, `mail_open` devolve
  `delivery` quando a mensagem é um relatório (`multipart/report` com a
  parte `message/delivery-status`): até 20 linhas `{recipient, action,
  status, detail}`, com 200 caracteres por campo, a ação entre as cinco
  do RFC 3464 e o destinatário com forma de endereço
  (`papeo_core::mailbox::delivery_status`). O leitor mostra
  uma linha por destinatário, como "o que o servidor informou", com o
  relatório original abaixo. É dado de fora: qualquer um pode mandar um
  relatório parecido, e o Papeo não o liga a uma mensagem enviada.
- **Envio:** SMTP derivado do servidor IMAP (tabela de provedores, senão
  `imap.` → `smtp.` na 465). Grava cópia em Enviados quando o provedor não
  faz isso sozinho. Com espera para desfazer (`outbox.rs`), o e-mail é
  conferido, guardado em `outbox/` e enviado no fim da espera por um thread
  próprio; quem tira a entrada da fila primeiro (o thread ou "Desfazer")
  vence. Sobras de uma sessão anterior voltam ao editor da conta.
- **Envio agendado (spec 41):** "Agendar envio" no editor guarda o e-mail
  em `scheduled/` (`scheduled.rs`, regras puras em
  `papeo_core::mail_schedule`): de 1 min a 365 dias à frente, até 20 por
  conta, sem a espera para desfazer. O laço de manutenção (`scheduled::tick`,
  também bloqueado) envia num thread próprio o que venceu: até 30 min de
  atraso envia (avisa se passou de 2 min), acima disso marca "Atrasado" e
  avisa; sem rede (o SMTP não responde), espera; conta mudada marca "Conta
  mudou"; a marca `sending` vai ao disco antes do SMTP e, se sobrar, vira
  "Pode ter sido enviado" (nunca reenviado sozinho); falha fica "Falhou"
  com aviso, e falha sem resposta do SMTP depois de começar a transação
  (tempo esgotado, conexão caída: pode ter sido depois do `DATA`) vira
  "Pode ter sido enviado" (`smtp_deliver` separa conectar/TLS/login, que
  nunca deixam dúvida, da transação);
  reenviar esse pede um segundo clique. A fila em disco é cifrada. Pasta virtual "Agendados" no leitor (`mail_scheduled`,
  `mail_schedule_cancel`, `mail_schedule_edit`, `mail_schedule_now`, este
  pela espera da spec 16). O rascunho no servidor continua como cópia.
- **Rascunhos (spec 18):** o editor salva na pasta Rascunhos do servidor
  10 s depois da última mudança, ao fechar e ao sair da tela. Cada
  rascunho tem um token que vira o `Message-ID`
  `<papeo-draft-<token>@papeo.draft>`; salvar grava a versão nova
  (`APPEND` com `\Draft`) e só então expurga as anteriores (`UID SEARCH
  HEADER Message-ID`). Enviar apaga o rascunho; abrir uma mensagem da pasta
  Rascunhos leva ao editor (rascunho de outro programa é substituído pelo
  UID).

### 8.5.2 Leitor do Talk (spec 29)

- **Conectar:** `talk_login` pede `POST /index.php/login/v2`, confere que a
  página de aprovação e o `endpoint` são do mesmo endereço e abre a
  aprovação no navegador; uma tarefa consulta o `endpoint` a cada 2 s (até
  20 min, cancelável). Com a senha de app, lê o id do usuário
  (`/ocs/v2.php/cloud/user`), grava `Service.talk` e depois o cofre.
- **Vigia** (`talk.rs`, um thread por conta, `Inner.talk` com geração como
  o IMAP): lista de conversas a cada 30 s com a conta na tela, 60 s fora;
  soma das não lidas vira o contador; última mensagem nova de outra pessoa
  vira aviso com `open = "talk:<token>"`, que `open_chat` transforma em
  `papeo://talk-reveal` (só em conta Nextcloud). Uma mudança de salas sai
  em `papeo://talk-rooms`. A cada dois minutos a próxima amostra igual
  também sai para recuperar um evento perdido. 401 marca `auth` e para.
- **Leitor:** a conversa aberta espera mensagens novas por
  `lookIntoFuture=1` (30 s); anteriores com `lastKnownMessageId`. Fotos e
  miniaturas vêm pelo backend como `data:` (cache curto na memória, até
  200 itens e 20 MB). Cliente HTTP só `https:` (redirecionamento para
  `http:` é recusado); downloads lidos aos pedaços com teto (2 MB imagem,
  200 MB arquivo), mesmo sem `Content-Length`.
- **Enviar arquivo:** `talk_upload` (caminho escolhido no seletor) e
  `talk_upload_bytes` (colado ou arrastado, spec 29 R18: corpo cru com o
  cabeçalho `{id, token, name}` e os bytes, no formato de
  `wa_upload_bytes`) acabam no mesmo envio: os bytes vão antes para um
  temporário do Papeo (`attachment::transfer_dir`, apagado no fim e ao
  abrir o app), e o arquivo segue aos pedaços com `Content-Length`.
- **Transcrição de arquivo de áudio (spec 59):** o arquivo de áudio de
  uma mensagem ganha "Transcrever" (pelo nome ou pelo tipo declarado;
  `lib/audioFile.ts`). `talk_transcribe` passa por `speech::transcribe_for`:
  toma a vez de transcrever (spec 58), baixa o arquivo pelo WebDAV para a
  memória (até 64 MB), confere `still_valid` e se a janela que pediu ainda
  existe a cada 250 ms, durante o download e enquanto o processo roda, e
  devolve o texto só a essa janela (`TranscriptDialog.svelte`). "Cancelar"
  e fechar a janela usam `transcribe_cancel`, que só atinge o próprio
  pedido. O texto vale enquanto a conversa está
  aberta e não é gravado. O anexo de áudio do e-mail segue o mesmo caminho
  por `mail_transcribe` (anexo guardado ou do servidor), no leitor e na
  janela da mensagem.
- **Etiquetas em mensagens (spec 60):** cada mensagem ganha "Etiquetar"
  nas ações (menos a linha do sistema); a etiqueta guarda nome, anotação,
  a data e a cópia do texto (`talk_label_set`, `lib/talkLabels.ts`), a
  marca fica na mensagem e a lista "Etiquetas" é a do WhatsApp
  (`LabelsPanel.svelte`, `LabelDialog.svelte`), com a etiqueta do Talk
  posta no formato dela. O clique na lista abre a conversa e carrega as
  anteriores até a mensagem (20 blocos); sem a conversa na lista ou sem
  achar a mensagem, mostra a cópia. `talk::messages` e `talk::wait`
  passam a resposta do servidor a `talk_labels::seen`: mensagem
  etiquetada que voltou apagada (`comment_deleted`, `deleted`, ou alvo de
  uma linha `message_deleted`) perde a cópia; com outro texto, a cópia
  acompanha. Desconectar o Talk apaga as etiquetas (a tela avisa antes).

### 8.5.4 WhatsApp pelo leitor (spec 52)

- **Escolha:** `Service.whatsapp_reader` (ao adicionar, "Abrir como";
  depois pelo botão da barra: `mail_show_site(id, false)` grava o campo,
  `wa_use_site` volta ao site de vez, mantendo as chaves). `whatsapp::sync`
  liga a sessão de cada conta vinculada e para as que saíram do leitor.
- **Vincular:** a tela mostra o aviso de cliente não oficial; `wa_link`
  apaga chaves de tentativa anterior e abre a sessão, que entrega o QR
  (SVG feito no Rust) ou o código. `Paired` grava a marca `linked`; os QR
  acabarem volta a `unlinked` com `expired`.
- **Mensagens:** cada evento da biblioteca vira `WaEvent`, tratado em
  ordem no thread da sessão: guarda (`Store::apply`), `papeo://wa-message`,
  contador (soma das não lidas, sem as silenciadas) e aviso. Não avisa
  mensagem própria, alteração, mais velha que 15 min, conversa silenciada
  nem com o site aberto por cima. Conversa aberta (`wa_open`), conta à
  vista e janela principal em foco: já lida, com o "lido" ao WhatsApp.
- **Resposta rápida:** `reply::send` usa `whatsapp::quick_reply` quando
  `Service::replies_by_api()`; sem conexão falha com `wa_down` (nada
  saiu); sem resposta em 40 s, "confira antes de mandar de novo".
- **Desvincular:** `wa_unlink` pede o logout (até 15 s) e apaga a pasta;
  remover a conta pede o logout em segundo plano (`forget_remote`) e a
  pasta sai com a da sessão. "Esqueci o PIN" só para as sessões: o
  aparelho fica na lista do celular até a pessoa tirar.
- **Mídia e arquivos:** a mensagem guardada leva a mensagem do protocolo
  (`Msg.media`, base64) que `Session::download` decifra; `wa_media` baixa
  com teto e prazo de 10 min, confere `lock::wipes()` e a conta depois do
  download e só então abre (`attachment::show_bytes`), salva
  (`mailbox::write_new` em Downloads) ou devolve `data:` com tipo fixo pelo
  tipo da mensagem. Antes da rede, procura no cache da conta
  (`papeo_whatsapp::cache`); mídia que expirou no servidor é pedida de novo
  ao celular de quem mandou (`media_reupload`) e a mensagem guardada passa
  a ter o caminho novo (`Store::set_media`); o que baixou só vai ao cache
  e ao guarda se a conta não mudou no meio (`epoch`). A tela baixa sozinha
  fotos e figurinhas quando entram na tela (`data`), com o espaço
  reservado pela proporção (`Msg.width`/`height`). `wa_upload` lê o
  arquivo (até 100 MB), envia ao CDN (`Session::send_file`) e guarda a
  mensagem enviada com a mídia.
- **Mensagens antigas e fotos (spec 54):** no topo das guardadas,
  `wa_older` lê a âncora (a mais antiga, sem linhas de chamada, também na
  memória) e pede ao celular (`Session::fetch_older`, o
  `fetch_message_history` do WhatsApp Web), sem guarda atravessando o
  `.await`; o lote volta como `HistorySync` `ON_DEMAND`
  (`History.on_demand`), que `on_older` passa a `Store::apply_older` (sem
  não lidas, ordem, prévia, nome ou silêncio) e avisa com
  `papeo://wa-older`. Sem resposta em 30 s, a tela oferece **Tentar de
  novo**; "nada mais antigo" não é pedido de novo até o app fechar. A foto
  abre por cima da conversa (`whatsapp/PhotoViewer.svelte`, com o `data`
  das miniaturas); **Abrir no app do sistema** é o `view` de antes.
- **Citação, reação, grupos e fotos:** `wa_send`/`wa_upload` com `quote`
  montam o contexto da citada guardada; `wa_react` grava a própria reação
  com `sender` vazio e emite `papeo://wa-message`. Nomes de grupo vêm de
  `list_participating` ao conectar e com grupo sem nome (no máximo a cada
  5 min), sem travar o estado. Edição e "apagar para todos" só valem do
  autor da mensagem (`store::same_author`).
- **Pasta da conta:** parar, apagar e começar a sessão passam por
  `Whatsapps.dirs` (trava assíncrona por pasta); paradas e limpezas são
  marcadas (`Cleanup`) antes de avisar a tela e passam na frente de uma
  sessão nova (`hold_for_start`); `stop` tem prazo de 10 s; a sessão de
  outra geração não grava o guarda; envio que termina
  depois de desvincular ou apagar (`epoch`) não volta ao guarda. Fotos de perfil (`wa_avatar`) ficam só na
  memória da conta (até 20 MB; sem foto, 1 h sem perguntar de novo) e
  saem ao desvincular e no bloqueio que apaga.
- **Organizar e minhas mensagens (etapa 4):** cada ação vai primeiro ao
  WhatsApp (`Session::chat_op`, com o intervalo da última mensagem
  guardada; `edit_text`, `revoke`, `delete_for_me`, `star`, `forward`) e
  só depois ao guarda, se a conta não mudou (`epoch`). Os mesmos estados
  chegam dos outros aparelhos como `WaEvent` (`Archived`, `Pinned`,
  `Locked`, `MarkedRead`, `ChatDeleted`, `ChatCleared`, `DeletedForMe`,
  `Starred`, `KeepArchived`) e pelo histórico (conversa nova). Mensagem
  nova tira do arquivo, salvo "manter arquivadas". Apagar ou limpar tira
  também a mídia do cache. Trancada: fora de `wa_chats` e recusada nos
  comandos até `wa_locked_open` (`lock::confirm`), por 10 min; fecha no
  `lock_app` (`close_locked`); o aviso não diz quem nem o quê, a resposta
  rápida recusa e o painel do contato não recebe o nome. "Lembrar depois"
  é só local: o thread da sessão confere a cada volta parada e a conversa
  volta como não lida, com aviso. `wa_open` põe o nome da conversa em
  `current_chat`, que o `Snapshot` mostra também sem o site carregado
  (painel do contato, R36).
- **Status, canais e comunidades (etapa 7, `whatsapp/social.rs`):** status
  chegam como mensagens de `status@broadcast` (`WaEvent::Status`) e vão a
  `status.json`, autor no número quando o LID é conhecido; o autor que
  apaga tira o próprio. Recibos de leitura em `status@broadcast` viram
  `StatusViewed`. Publicar recalcula os destinatários na hora: a
  privacidade de status que o celular sincroniza (`status().audience()`) e
  a agenda (`ContactUpdate`, guardada em `contacts`; pedida ao celular uma
  vez por sessão quando falta), tudo em LID (`Session::people_lids` usa o
  mapa da biblioteca e o aprendido), sem os bloqueados
  (`blocking().get_blocklist()` a cada publicação); na dúvida, recusa. O
  arquivo sobe antes (`status_upload`) e os destinatários são calculados
  logo antes de `status_send`, que declara a privacidade usada. A cópia
  inteira da agenda (`from_full_sync`) é fechada na gravação, 10 s depois
  do último contato dela: quem não veio sai, se a cópia trouxe ao menos
  metade da agenda guardada; a queda da conexão a descarta. A gravação também poda os
  status passados de 24 h. Apagar manda o `revoke` aos mesmos
  destinatários. Canais não gravam nada: publicações,
  mídia (sem cifra, conferida pelo SHA-256) e contagens vêm do servidor;
  as opções das enquetes ficam na memória da conta (até 2000) para contar
  os votos ao vivo, que chegam pelo hash. A escuta ao vivo
  (`subscribe_live_updates`) é renovada numa tarefa da conta até o canal
  trocar, o leitor fechar ou a sessão parar. Comunidades vêm de
  `list_participating` e `get_subgroups`; entrar usa `join_subgroup` e,
  com aprovação, fica pendente. Status de contato com conversa trancada,
  quem viu com conversa trancada e grupo trancado da comunidade só
  aparecem com "Trancadas" aberta; a trava vale por qualquer endereço da
  pessoa (`Store::person_locked`), e o autor guardado pelo LID passa ao
  número quando o par é aprendido.
- **Chamadas (spec 53):** a oferta vira aviso ("‹Nome› está ligando", sem
  nome em conversa trancada) e a faixa da janela principal
  (`CallBar.svelte`, por cima de tudo; como ela fica onde os avisos da
  janela saem, enquanto está à vista é ela quem os mostra, no lugar da
  linha de estado: `notice`/`onshowing`, spec 53 R19); a da fila e as que
  param sem atender viram linha na conversa (`Store::add_call`, uma por
  código).
  Atender e ligar (voz, individual, uma chamada por vez no app:
  `CallSlot`) abrem o microfone na janela `ui` (`getUserMedia` com
  cancelamento de eco, redução de ruído e ganho do sistema; worklet
  `callWorklet.js` para 16 kHz); os blocos vão por `wa_call_mic` e o som
  volta pelo `Channel` em bytes crus. Mudo manda zeros. A chamada acaba com
  **Desligar**, pelo outro lado, por problema de mídia, com a sessão
  parando ou a janela deixando de receber o som; no fim, a linha "feita" ou
  "recebida" com a duração, "sem resposta" ou "perdida".
- **Etiquetas em mensagens (spec 57):** ficam no guarda da conta
  (`store/labels.rs`), não no `organizer.json`: têm o texto das mensagens e
  o endereço da conversa, e nada do leitor do WhatsApp entra no backup nem
  na sincronização. Diferente do resto da pasta, não voltam do WhatsApp:
  por isso o arquivo de versão mais nova não é regravado e o ilegível é
  posto de lado. A etiqueta guarda a própria cópia da mensagem porque o
  histórico é cortado (500 ou 10.000 por conversa) e a favorita some com
  ele; a cópia do áudio é feita depois da resposta do comando, pelo mesmo
  caminho de `media` (`media_bytes`: cache ou download, com as guardas de
  geração da conta e de `lock::wipes`), e também quando a pessoa toca o
  áudio na conversa. Gravar a cópia acontece sob o lock do guarda: conta
  desvinculada ou apagada já está vazia ali e nada é escrito na pasta
  (por isso a gravação de até 16 MB não foi tirada do lock; a leitura
  foi). Mídia baixada que termina depois de a mensagem ser apagada sai do
  cache em seguida (`media_bytes` confere depois de gravar). A
  tela pede a lista inteira (`wa_labels`) ao abrir, a cada
  `papeo://wa-labels` e quando "Trancadas" abre ou fecha, e deriva dela a
  marca de cada mensagem; o guarda marca `labels_changed` e quem mexeu
  nele avisa (`emit_labels`), inclusive depois de cada evento da sessão.
  O clique na lista pergunta antes ao backend se a mensagem ainda está
  guardada (`wa_label_stored`): sem ela, mostra a cópia sem carregar a
  conversa à procura. As etiquetas sobrevivem à conversa que sai pelo teto
  de 500 conversas (o nome vem de onde ainda houver).
- **Transcrição local de áudio (spec 58):** "Transcrever", no áudio ou no
  menu da mensagem de voz ou áudio em Opus, chama `wa_transcribe`.
  Depois das conferências baratas (leitor, trancadas, a mensagem ter
  áudio), `speech::begin` toma a vez (um áudio por vez no app; sem modelo
  ou com outra transcrição, nada é baixado). O áudio vem da cópia da
  etiqueta, se houver (sem rede; vale para o que já saiu da conversa), ou
  de `media_bytes`. As guardas (leitor com o app desbloqueado, trancadas,
  época da conta e `lock::wipes`) são conferidas de novo depois de cada
  espera e a cada 250 ms enquanto `speech::transcribe` roda o processo
  `--speech-worker`: qualquer uma encerra o trabalho. O andamento e o fim
  vão por `papeo://wa-transcribe`. O texto é gravado por
  `Store::set_transcript` na mensagem (a cópia da etiqueta acompanha) ou
  só na cópia, entra em `searchable()` (a busca da conversa mostra o
  trecho falado) e some quando a mensagem é apagada para todos. Mensagem
  antiga que o Papeo só tem na memória (spec 54) perde a transcrição ao
  fechar a conversa; etiquetada, ela fica na cópia. Sem modelo, com áudio
  que não é Opus ou fora dos limites, a resposta é o motivo, sem rodar
  nada.

### 8.5.3 Arquivos do Nextcloud (spec 51)

- **Conexão:** a mesma `TalkAccount` e senha de app do leitor do Talk. Na
  tela Documentos, uma conta com o Talk pelo site conecta com
  `cloud_login` (Login Flow v2 com `site = true`): a conta não vira leitor
  e o vigia não liga. "Abrir no leitor" (`mail_show_site(false)`) zera
  `site` e liga o vigia; `cloud_logout` só desconecta a conta com `site`.
- **Navegar:** `cloud_list` (`PROPFIND` `Depth: 1`), `cloud_favorites`
  (`REPORT oc:filter-files`), `cloud_shared` (OCS
  `shares?shared_with_me=true`), `cloud_search` (`SEARCH` por
  `displayname`, até 200). Respostas até 16 MB e 5000 itens; caminhos de
  `href` decodificados e conferidos (`clean_path`: sem `.`, `..`, `\` ou
  controle; o `href` precisa ser da pasta do `uid`). Cada comando confere
  `still_valid` (bloqueio, "Esqueci o PIN", conta trocada) antes de
  devolver.
- **Abrir:** `cloud_open` lê o item (`Depth: 0`); se o cliente oficial
  sincroniza o caminho e o arquivo local tem o mesmo tamanho e data (até
  2 s) e é PDF, `.xlsx`, `.csv` ou `.docx`, abre o caminho resolvido (e
  conferido dentro da pasta sincronizada) no leitor/editor do Papeo; nada
  vai do arquivo local ao app do sistema por um clique;
  senão, baixa como o anexo do Talk (`talk::file`, teto de 200 MB) para a
  visualização (spec 21) ou Downloads. Pasta com criptografia de ponta a
  ponta não abre.
- **Baixar:** `cloud_download` grava aos pedaços num temporário e move para
  Downloads com nome exclusivo e marca de internet; sem teto de tamanho,
  mas recusa ou interrompe se sobraria menos de 1 GB livre no menor dos
  dois discos (temporário e Downloads).
- **Enviar e organizar (etapa 2):** `cloud_pick` abre o diálogo do
  sistema no backend; `cloud_upload` envia um arquivo por vez: até 100 MB
  num `PUT` aos pedaços com `If-None-Match: *` (ou `If-Match` com o ETag
  visto, ao substituir); acima, envio em partes (`MKCOL` em
  `/remote.php/dav/uploads/<uid>/papeo-<id>`, partes de 10 MB, `MOVE
  .file` com `Overwrite: F`, conferindo antes o destino); falha ou
  cancelamento apaga a pasta de envio. Nome existente devolve `exists`
  (a tela pergunta) ou ganha " (2)"…. Progresso em
  `papeo://cloud-transfer` (200 ms). `cloud::Transfers` (lock próprio)
  guarda conta e sinal de cancelar; desconectar, remover a conta e
  "Esqueci o PIN" cancelam, o bloqueio não. `cloud_mkdir` (`MKCOL`),
  `cloud_move` (`MOVE`/`COPY` com `Overwrite: F`; pasta para dentro de si
  recusada) e `cloud_delete` (lixeira do servidor).
- **Editar e salvar de volta (etapa 3, `cloud_work.rs`):** `cloud_edit`
  abre direto o arquivo do cliente oficial na mesma versão (R22); senão
  baixa para `cloud-work/<id>/` (até 500 MB, 1 GB livre) guardando o ETag
  do `GET` e abre no editor pelo caminho. `sheets::save_to`,
  `writer::save_to` e `pdf::save_to` chamam `cloud_work::saved` depois de
  gravar: um `PUT` por vez com `If-Match` (gravação durante o envio é
  enviada no fim); 2xx guarda o ETag novo (`OC-ETag`/`ETag`, ou um
  `PROPFIND`), 412 = conflito, outro erro = falha. `cloud_work_copy` envia
  como "<nome> (cópia do Papeo AAAA-MM-DD HH-MM)" com `If-None-Match` e a
  janela passa a salvar nele. Fechar (pela janela, pelos `*_close` dos
  editores ou na saída do app, que conta "não enviado" como alteração)
  com envio pendente, falho ou em conflito emite `papeo://cloud-unsent`;
  `cloud_work_discard` cancela o envio e fecha, `cloud_work_stay` para a
  saída. "Salvar como" fora da cópia a desliga (`cloud_work::moved`).
  Desconectar ou remover a conta cancela os envios (`cancel_account`).
  No envio em partes com "Substituir" (`cloud.rs`), a ETag é conferida de
  novo antes do `MOVE` final.
- **Anexar e compartilhar (etapa 4, `cloud_share.rs`):** OCS
  `files_sharing/api/v1/shares` com JSON: criar link (`shareType` 3,
  `permissions` 1/3/15, `password`, `expireDate`, `publicUpload` só em
  pasta editável) depois de ler as regras em `cloud/capabilities`; listar
  com `path`, `reshares=false`; apagar pelo id numérico; compartilhar na
  conversa (`shareType` 10, `shareWith` = token conferido). `cloud_attach`
  lê até o limite que ainda cabe no e-mail e devolve base64.
- **Reconectar:** `cloud_login` numa conta já conectada refaz o Login Flow
  v2 com o mesmo `site` e revoga a senha de app anterior depois de gravar
  a nova; `cloud_accounts` só dá `connected` com a senha no cofre.
- **Rede:** o cliente de `talk.rs` (também do Talk) segue
  redirecionamento só para a mesma origem e no máximo 9 vezes; erros de
  rede saem sem a URL.
  Anexo: WebDAV `GET`; envio grava na pasta de anexos do Talk com
  `If-None-Match: *` e compartilha na conversa (`shareType` 10).
  Chamadas abrem no navegador.

### 8.5.1 Resumo do silêncio (spec 17)

Com o não perturbe ou o horário silencioso valendo, `notify::deliver`
conta (em `Inner::silence`, `papeo_core::SilenceLog`) as mensagens que só o
silêncio segurou: conta notificando, sem silêncio próprio, dentro do modo e
fora da vista. `silence::check` (laço de manutenção, `set_dnd`,
`set_quiet_hours`, bandeja) vê a saída do silêncio, guarda o
`SilenceSummary` (só na memória) e mostra a notificação; o cartão do Início
lê `Snapshot.silence_summary` (vazio bloqueado; sem conversas com a prévia
oculta).

### 8.6 Laço de manutenção (a cada 15 s)

- `economy.rs` aplica inatividade, modo, IMAP e limite de sites, do
  menos recente para o mais recente. A cada minuto aproveita o relatório
  da recarga para aplicar a meta global (processo do app e sites medidos).
  A coleta ocorre fora do lock. Para hibernar ou recarregar por RAM,
  a thread de manutenção confere o site ocioso e retira seu rótulo
  sob o lock. O Wry enfileira o fechamento no loop da janela. A
  recarga manual e a retomada do repouso também podem afetar janelas
  em transferência e fecham fora do lock. A transferência executa na
  thread da interface e a criação ocorre sem o lock. Antes de hibernar,
  o Papeo reconfere
  uso, painel, janela separada, download, conversa pendente,
  rascunho e mídia. O último sinal positivo do editor ou da mídia
  continua valendo se os temporizadores do site forem congelados.
  `Inner.sleeping_mail` registra na sessão os sites que dormiram com
  IMAP conectado. Assim, desligar a meta depois da hibernação preserva
  o retorno do site em caso de falha do IMAP, salvo em Sob demanda.
- No Windows, o controlador WebView2 19 recebe o nível Low para sites
  ocultos e Normal ao exibir. Sem essa interface, o ciclo de vida segue
  normalmente. O Tauri 2.13 cria um perfil nomeado por sessão apenas para
  contas novas com adesão por `PAPEO_EXPERIMENTAL_PROFILES=1` e WebView2 ≥ 102.
  O campo opcional `Service.webviewProfile` vale falso na ausência. Sem
  migração, o app confirma o nome com a página em branco antes de navegar.
  A remoção usa a fila persistente e protege sessões em uso. A medição
  agrupa por PID do navegador, deduplica processos e rateia os bytes.
- `resources.rs` acompanha a carga física do Windows no ciclo de 15 s.
  Com pelo menos 90% em uso e menos de 1,5 GiB disponíveis por duas
  leituras, Equilibrado e Economia podem hibernar um site automático
  elegível após três minutos de inatividade. O prazo personalizado tem
  prioridade. O intervalo entre intervenções adicionais é de pelo menos 60 s.
- Atualiza o estado das contas: desconectada, ou "não responde" (só a
  visível, com a janela focada, sem sinal há 75 s).
- Bloqueio automático por tempo ou ao esconder a janela.
- Lembretes (`organizer::tick`), envio agendado de e-mail
  (`scheduled::tick`, spec 41), sincronização e atualização.
- A cada 60 s, recarrega a conta acima do limite de memória (parada há
  10 min, no máximo 1 vez por hora, sem mídia).
- **Volta do repouso:** salto de ≥ 5 min no relógio de parede. Espera a
  pessoa presente e a rede, e então reabre as contas (`webviews::restart`),
  com pausa de 0,5 a 3 s conforme a prontidão do site anterior e a carga do Windows.

### 8.7 Central, contas e processamento local (spec 62)

- [Contrato e verificação](specs/62-central-e-comunicacao.md). Os componentes em `src/lib/communication/` carregam sob demanda. A central lê os registros cifrados e as listas locais antes de qualquer atualização manual. A pesquisa de e-mails na paleta usa `mail_search_session` e `mail_search_global`. O cancelamento ocorre entre comandos IMAP e a ordenação é restrita à página.
- `src/lib/social.json` é o catálogo compartilhado com `papeo-core::social`. `social_open` valida a conta ativa, o modo e o destino. O atalho abre o site oficial ou o navegador por ação da pessoa. Nenhuma permissão nova em `services`.
- `mail_relay` configura ou testa SMTP com senha separada, vinculada à sessão, fora do backup. O destino da sondagem e o do envio passam pela mesma resolução. Um rascunho novo leva o escopo de origem. Um envio incerto continua exigindo revisão.
- `talk_rooms` pode reaproveitar a amostra da conta por 15 segundos. `talk_change` consulta capacidades e mensagem antes de editar ou apagar. No WhatsApp, a mídia vai ao leitor em bytes. Acima de 128 mensagens, `msgs/<hash>.json` passa a apontar para blocos em `msgs/<hash>.parts/`. O manifesto só muda após a gravação dos blocos. Versões antigas podem não ler esse formato.
- `local_assist` só consulta o Ollama em `127.0.0.1:11434` quando solicitado. Não usa proxy, redirecionamento, download de modelo ou ferramentas. Um único pedido por vez. Cancelar e bloquear invalidam a operação. A revisão do trecho e o uso do resultado são decisões separadas.

## 9. Concorrência

- `AppState::lock()` protege `Inner`. **Nunca** segurá-lo durante
  `add_child`, `is_focused`, `with_webview` com espera ou métodos de
  bandeja/menu: eles esperam a thread principal, e os callbacks da thread
  principal pegam o mesmo lock (deadlock).
- Comandos são `async`. Eventos de menu e de notificação rodam em
  `async_runtime::spawn` ou em thread própria.
- Gravação em disco fora do lock: `DiskWriter` prepara o conteúdo sob o
  lock e grava depois, com ticket para manter a ordem.
- Ordem de locks em `publish`: `LAST` primeiro, depois o estado. Quem
  segura o lock do estado nunca chama `publish`.
- IO bloqueante (IMAP, SMTP, arquivos grandes, PIN) vai para
  `spawn_blocking` ou para um thread do subsistema.
- Planilhas: cada documento tem a própria thread (o `Workbook` não é
  `Send`); comandos mandam tarefas por canal e esperam em
  `spawn_blocking`. O registro dos documentos (`sheets.rs`) tem lock
  próprio, nunca segurado junto do `AppState::lock()` nem durante chamadas
  de janela.
- Leitor de PDF: o registro (`pdf.rs`) tem lock próprio; cada trabalhador
  tem o lock `io` (um pedido por vez, segurado durante a espera) e o de
  falha, nunca junto do registro, do `AppState::lock()` nem de chamadas de
  janela. O esquema `papeo-pdf` responde em `spawn_blocking`.
- Chamadas do WhatsApp (spec 53): `Whatsapps.call` (`CallSlot`) tem lock
  próprio, pego sozinho (nunca com `lock_accounts`, um `lock_store` ou o
  `AppState::lock()`); o `CallBook` da sessão só dentro dela; nenhum guarda
  atravessa `.await`. O microfone vai por fila de 4 blocos que descarta o
  mais velho (`force_send`), sem esperar. Toda parada de sessão (`sync`,
  troca em `start_session`, `stop_all`, `stop_quiet`, `unlink`,
  `forget_remote`) solta a vaga da conta
  (`drop_call_of`): o fim vindo da sessão velha não chega.
- Transcrição de áudio (spec 58): `Speech` tem lock próprio e curto (o
  download em andamento, o último erro e a vez da transcrição), nunca
  junto do `AppState::lock()`, de `lock_accounts` ou de um `lock_store`, e
  nunca durante espera. Um download e uma transcrição por vez no app. O
  processo é vigiado numa thread de `spawn_blocking` (prazo, cancelar,
  bloqueio do app, memória) a cada 250 ms; a escrita do áudio e a leitura
  das respostas ficam em threads próprias. A vez é devolvida por `Drop`.
- Remetente escolhido (spec 67): `Draft.from` (`serde(default)`, também na
  fila de espera e no agendado); só vale endereço de
  `MailAccount::owns`.
- E-mail adiado (spec 68): a chave `snooze-` das pendências da central
  (`communication/snooze.ts`); mudá-la faz os adiados voltarem à lista.
- Regras de e-mail (spec 71): `MailAccount.rules` (`serde(default)`, vai no
  backup), `MailRule` em `api.ts` e o evento `papeo://mail-rules`.
- Etiquetas do Talk (spec 60): `TalkLabels` tem mutex próprio, que cobre
  ler o arquivo, mudar e gravar (E/S curta). A ordem é `TalkLabels` →
  `AppState::lock()` (por um instante, para ler a conta); ninguém pega
  `TalkLabels` com o `AppState::lock()` na mão (`forget`,
  `account_changed`, `prune` e `drop_all` são chamados fora dele). Nenhum guarda atravessa `.await`.
- A interface ignora estado atrasado: `Snapshot.rev` cresce a cada mudança
  publicada e `fresher()` só aceita `rev` igual ou maior.

## 10. Segurança e privacidade

| Ameaça | Defesa |
|---|---|
| Site remoto chamando comandos do app | Capability `services` só com dois comandos; a conta é identificada pelo rótulo da webview, nunca pelo payload |
| Página de terceiros dentro da conta (link, iframe) se passando pelo serviço | Notificação, "desconectado", microfone/câmera e resposta rápida exigem a página do próprio site (`same_site`) |
| Alguém com acesso físico ao computador | Bloqueio (Touch ID/Windows Hello ou PIN com Argon2id e espera crescente); webviews escondidas e interface `inert`; proteção contra captura de tela opcional (também na mini janela). "Esqueci o PIN" só desbloqueia depois de sair das contas e encerrar IMAP/Talk com os dados locais deles (senhas, endereços, listas, fila); falha local mantém bloqueado ([spec 05](specs/05-bloqueio-e-privacidade.md), R11); login do Talk/Drive que termina bloqueado ou depois de uma recuperação começada não grava nada e revoga a credencial (`lock::wipes`, R15) |
| Prévia indiscreta | `notification_preview`: tudo, só remetente ou nada |
| Arquivo baixado malicioso | `safe_file_name` (separadores, bidi, nomes reservados do Windows), nunca sobrescreve, marca de arquivo baixado (quarentena no macOS, `Zone.Identifier` no Windows); visualização sem HTML/SVG |
| E-mail com HTML hostil | ammonia com lista curta de tags, `cid:` vira `data:`, quadro sem scripts e com CSP, imagens de fora só com clique |
| E-mail guardado para ler sem rede (spec 42), fila de envio agendado (spec 41) e envios em espera (spec 16) | Opção desligada por padrão (sem rede); cifra com chave no cofre (`vault_key.rs`); nomes de arquivo aleatórios (no macOS, arquivo 0600 na mesma pasta: não protege de quem lê a pasta inteira); limites, limpezas e "Esqueci o PIN"; comandos recusam com o app bloqueado; o HTML guardado é o já limpo e é descartado se a limpeza mudar (`SANITIZER_VERSION`); nada de assunto, remetente ou corpo no log |
| Credenciais de e-mail | Arquivo 0600 (macOS) ou Gerenciador de Credenciais (Windows); `Debug` sem o segredo. Escolha consciente: as Chaves do macOS pediriam senha a cada versão (sem ID de equipe da Apple) |
| Acesso ao Talk | Senha de app do Login Flow v2 (nunca a senha da pessoa), só para o servidor `https:` informado, conferido no login; no mesmo cofre; revogada ao desconectar ou remover a conta. Token de conversa e caminho de arquivo validados antes de virar URL; mensagens mostradas como texto |
| Sincronização | Cifra de ponta a ponta (Argon2id + XChaCha20-Poly1305) com frase-senha; o Google só vê blobs cifrados |
| Atualização adulterada | Pacotes assinados e conferidos pelo plugin; instalação com clique ou, só com o sim da pessoa, sozinha um dia depois de o app ver a versão, contado no próprio computador (tempo de trocar uma versão ruim antes de ela chegar a todos); Actions fixadas por SHA; atestação de origem |
| Login OAuth interceptado | PKCE S256 + `state`, retorno só em `localhost` |
| Diagnóstico colado em suporte vazando dados (spec 48) | Lista fechada de campos (`ReportInput`), erros só como códigos fixos e varredura final (identidade, endereços, caminhos); pré-visualização antes de copiar; nada vai ao disco sem "Salvar em arquivo…"; só a capability `default` |
| Áudio malformado ou hostil na transcrição (spec 58) | Decodificado e transcrito num processo separado sem webview, comandos nem rede, com teto de memória e prazo; o app só confere o começo do arquivo (`looks_like_audio`) e o tamanho; os leitores de MP3, MP4 e WAV (spec 59), que recebem arquivo de qualquer remetente de e-mail ou do Talk, também só rodam ali; o texto devolvido é validado (UTF-8, sem caracteres de controle, até 20.000 caracteres) e mostrado como texto |
| Modelo de transcrição trocado no caminho ou no servidor | Endereço, revisão, tamanho e SHA-256 fixos no código; arquivo que não confere é apagado e nunca aberto; só a pasta com a marca `ok` é usada |
| PDF malformado ou hostil | Lido e desenhado num processo separado sem webview nem comandos, com teto de memória e prazo; queda fecha só aquele leitor com aviso; sem JavaScript nem rede; imagens só para a janela dona e sem cache em disco; links só `http`/`https`/`mailto` |
| Senha de PDF protegido (spec 46) | Pedida na janela do leitor bloqueada; verificada no trabalhador; só em memória (`Zeroizing`, `Debug` redigido), apagada ao fechar a janela; nunca em `pdf-positions.json`, backup, sincronização, log ou erro; ao bloquear o app, o digitado some e os comandos são recusados. Permissões do `/P` são cortesia ao autor, não barreira |

Riscos aceitos: qualquer página aberta dentro da webview de uma conta pode
notificar em nome dela (só esse comando, com o limite de frequência).
Notificações push disparadas pelo service worker não passam pelo shim.
`same_site` usa uma lista curta de sufixos, não a Public Suffix List, e
aceita só endereços exatos como apelidos da Microsoft
(`teams.microsoft.com` ↔ `teams.cloud.microsoft`; `outlook.office.com`,
`outlook.office365.com` ↔ `outlook.cloud.microsoft`). Para Teams e
Outlook, a página de login da Microsoft (`login.microsoftonline.com`,
`login.live.com`) também marca "desconectado", e só isso. O Nextcloud
(Talk) é reconhecido pela própria página (`<head data-requesttoken>`), em
qualquer domínio: a tela de visitante (`#body-login`) marca
"desconectado", e os números das conversas viram o contador.

## 11. Plataformas

| Assunto | macOS | Windows |
|---|---|---|
| Webview | WKWebView, sessão por `profile_identifier` | WebView2, pasta por sessão ou perfil nomeado experimental |
| User-agent | Safari (o WhatsApp recusa o WKWebView sem o token "Safari") | o do Edge/WebView2 |
| Notificação | `UNUserNotificationCenter` (dentro do `.app`), senão o plugin | toast WinRT com `<input>` |
| Bloqueio | `LAPolicy::DeviceOwnerAuthentication` | Windows Hello; PIN do Papeo sem Hello |
| Atalhos | menu nativo (funcionam com o foco no site) | só com o foco na interface |
| Anexos | Quick Look (`QLPreviewView`) | webview com `file://`; Excel/Word só "Abrir no app" |
| Memória | footprint (`proc_pid_rusage`) | árvore de processos do WebView2 |
| Instalador | `.dmg` / `.app`, certificado autoassinado | NSIS, sem assinatura |
| Microfone da janela principal (voz e chamadas do leitor do WhatsApp, specs 52 e 53) | o WKWebView libera e o macOS pede pela `NSMicrophoneUsageDescription` | pedido do próprio WebView2 na primeira vez |
| "Abrir com" `.xlsx`/`.csv` (spec 35 R27, R28) e `.pdf` (spec 36 R10) | `CFBundleDocumentTypes` no `Info.plist` (Editor nas planilhas, Viewer no PDF `com.adobe.pdf`; rank Alternate); arquivo chega por `RunEvent::Opened` | ganchos NSIS (`src-tauri/nsis/hooks.nsh`): ProgID `Papeo.<ext>`, `OpenWithProgids` e `Applications\papeo.exe`, sem trocar o padrão da extensão (o `bundle.fileAssociations` do Tauri trocaria); `tauri-plugin-single-instance` entrega os argumentos da segunda execução; arquivo na linha de comando abre no `RunEvent::Ready`. O pedido despacha pela extensão (`sheets::open_document`: `.pdf` no leitor, o resto no editor), com a mesma fila do bloqueio |

## 12. Contratos compartilhados (consultar impacto antes de mudar)

- Comandos e ACL: `src-tauri/build.rs`, `src-tauri/capabilities/`,
  `src/lib/api.ts`, `src/lib/devMock.ts`.
- Memória (spec 12). `set_preferences` e o arquivo de configuração aceitam
  `memoryProfile` (performance, balanced, economy) e `memoryBudgetMb`
  (zero desliga, senão 512 a 65536 MiB). `Service.memoryPolicy` aceita
  automatic, always e onDemand. `set_hibernation` mantém `minutes` e aceita
  `policy` opcional. Zero minutos segue o perfil. Arquivos antigos usam
  performance, zero e automatic. Nenhum comando ou permissão adicional.
- Estado e locks: `state.rs`, `webviews.rs`, `notify.rs`, `tray.rs`,
  `downloads.rs`, `sheets.rs` (registro dos documentos e saída do app).
- `Snapshot.split` (`SplitView {dir, panes, ratios, collapsed}`, spec 44)
  e o cálculo dos painéis, repetido em `Split::rects` (Rust) e
  `src/lib/splitLayout.ts` (interface): mudar um exige mudar o outro
  (`tests/split-layout.test.mjs` e os testes de `state.rs` usam os mesmos
  números).
- Planilhas (`sheetApi`): `sheet_view` devolve `spills` (áreas derramadas
  `[r1, c1, r2, c2]` que cruzam a vista) e, por célula, `spill`
  (`{ why: "cell" | "merge" | "edge" | "size", at? }`) no `#SPILL!`; o
  erro `blocked.spill` recusa editar célula derramada (spec 45). Formato
  `.xlsx` gravado: `cm`, `ref` e `xl/metadata.xml` das matrizes dinâmicas.
- Documentos de texto: o contrato `writer_doc`/`writer_apply`
  (`src-tauri/src/writer.rs` ↔ `src/lib/writer/types.ts`): intervalos
  `src` (`[início, fim]` em bytes do XML aberto) e ids de bloco são a
  identidade dos originais durante a sessão; mudar o desenho do modelo no
  crate muda os dois lados. O PDF (`docx::layout::to_pdf`) recebe o
  `FontBook` (pastas e fonte de reserva) do chamador: o app passa as
  pastas do sistema e `papeo_pdf::edit::sans_font()`.
- Leitor de PDF: `pdf.rs` (registro e esquema `papeo-pdf`), `pdf_worker.rs`
  (quadros app↔trabalhador, inclusive a senha do PDF cifrado no `Unlock`/`AddSource`; os dois lados vêm do mesmo executável) e a CSP
  (`img-src` com `papeo-pdf:`/`http://papeo-pdf.localhost`; `media-src`
  com `data:` e `blob:` para áudio e vídeo do WhatsApp — voz, vídeo da
  conversa, status, canais e a prévia ao publicar —, sem eles o `<audio>`
  e o `<video>` falham antes de tocar).
- Arquivos do Nextcloud: `TalkAccount.site` decide leitor e vigia
  (`Service::talk_reader`, `Inner::reader`, `can_reply`, `talk::sync`,
  `diag.rs`, `webviews::show_site`, `Topbar.svelte`, `App.svelte`,
  `devMock.ts`); mudar o sentido exige mudar todos.
- WhatsApp pelo leitor: `Service.whatsapp_reader` decide leitor, sessão
  e resposta pela conexão nativa (`Service::wa_reader`/`replies_by_api`,
  `Inner::reader`, `can_reply`, `whatsapp::sync`, `webviews::show_site`,
  `Topbar.svelte`, `App.svelte`, `devMock.ts`; `ServiceView.chat` vem do
  leitor com o site descarregado); o formato de
  `papeo_whatsapp::store` é o arquivo guardado (mudar campo exige
  `serde(default)`).
- Cópias de trabalho do Nextcloud: `cloud_work::saved`, `closed`,
  `unsent` e `is_work` são chamados pelos `save_to`, `on_event`
  (`CloseRequested`/`Destroyed`) e `close_attachments` de `sheets.rs`,
  `writer.rs` e `pdf.rs`; um editor novo precisa das mesmas chamadas.
- Formato persistido: `crates/papeo-core/src/store.rs`, `service.rs`,
  `settings.rs`, `organizer.rs`, `sync.rs`, `pdf_positions.rs`.
- Idioma: frases marcadas com `t`/`tr` são chaves dos catálogos
  (`src/lib/i18n/en/`, `crates/papeo-core/src/i18n/en_*.rs`); mudar a
  frase em português exige mudar a chave no catálogo.
- Script injetado: `notification_shim.js` (e os testes
  `tests/*-shim.test.mjs`).
- Recentes e resposta rápida: `RecentView` (`open` = `talk:<token>` no
  Talk, spec 43; `wa:<jid>` no WhatsApp pelo leitor, spec 52;
  `state::is_api_key`), comando `send_reply(id, chat, text, open?)`,
  `ServiceKind::supports_chat`/`replies_by_api`/`can_chat` (lista única) e
  `SLACK_TEAMS_MEASURED` ↔ `SITE_REPLY_READY` do shim (mudam juntos).
- Geração das ações do e-mail: parâmetro `validity` dos comandos `mail_*`
  por UID e a marca `papeo-stale:` do erro (`papeo_core::mail::STALE_MARK`,
  `api.isStaleMail`); a marca `papeo-offline:` do erro de conexão do
  leitor (`papeo_core::mail::OFFLINE_MARK`, `api.isOfflineMail`; spec 42).
- E-mail guardado sem rede: `papeo_core::mail_offline` (formato e regras),
  `MessageView`/`Attachment` com `Deserialize` e `serde(default)` (mudar
  um campo muda o arquivo guardado; suba `VERSION` ou
  `SANITIZER_VERSION` quando o antigo não servir).
- Transcrição de arquivo (spec 59): `speech::transcribe_for` é o caminho
  único do Talk e do e-mail (quem busca o arquivo entra como futuro; as
  guardas de cada um entram como `stop`). O pedido é identificado por
  `speech::Ticket` (rótulo da janela e número); o texto não é persistido.
- Transcrição de áudio (spec 58): os quadros do processo
  (`speech_worker::Job` e `Reply`, sobre `pdf_worker::write_frame` e
  `read_frame`), o catálogo `papeo_speech::MODELS` (a marca `ok` guarda a
  revisão: mudar a revisão de um modelo faz o já baixado deixar de valer,
  e a pessoa baixa de novo; o SHA-256 não é refeito a cada uso) e
  `Msg.transcript` (campo opcional nos arquivos de mensagens e em
  `labels.json`).
- Confirmação de entrega (spec 61): `Draft.delivery` (com `serde(default)`
  nos arquivos do agendado e da espera do envio), o cabeçalho de rascunho
  `papeo_core::mailbox::DELIVERY_HEADER`, `MessageView.delivery` e
  `DeliveryLine` (vão à cópia guardada sem rede; campo ausente lê vazio) e
  `MailDraft.delivery`/`MailMessage.delivery`/`MailDeliveryLine` em
  `api.ts`.
- Imagem no texto do e-mail (spec 64): `Draft.body_html` pode levar `img`
  com `data:` (PNG, JPG, GIF ou WebP), também no agendado e na espera do
  envio. `signature::sanitize_body_html` é a única porta: outra origem de
  imagem é retirada. No envio elas viram partes `cid:`, e
  `mailbox::draft_view` as devolve como `data:`.
- Lembrete sem resposta (spec 65): `Draft.remind_days` (`serde(default)`) e
  `MailDraft.remindDays`, o cabeçalho de rascunho
  `papeo_core::mailbox::REMIND_HEADER` e a chave `auto-` das pendências da
  central (`communication::REMINDER`), por onde a procura as reconhece:
  mudá-la solta os lembretes já criados.
- Etiquetas do Talk (spec 60): `papeo_core::talk_labels` (`Label`, `Kept`,
  `Owner` e a versão de `labels.json`; mudar um campo muda o arquivo
  guardado) e `TalkLabel`/`TalkKept` em `api.ts`, que `lib/talkLabels.ts`
  converte para o `WaLabel` que `LabelsPanel.svelte` e `LabelDialog.svelte`
  recebem (mudar `WaLabel` ou esses dois componentes afeta os dois
  leitores).
- Arquivos cifrados com chave do cofre (`vault_key.rs`): nomes
  `mail-offline`, `mail-scheduled` e `mail-outbox` e os dados associados
  `papeo/mail-offline/v1`, `papeo/mail-scheduled/v1` e
  `papeo/mail-outbox/v1`; mudar um deles torna
  os arquivos guardados e a fila agendada ilegíveis.

## 13. Decisões

Resumo; os detalhes e o histórico ficam nas especificações.

| Decisão | Por quê | Alternativa descartada |
|---|---|---|
| Tauri + webview do sistema | RAM e tamanho do instalador | Electron/Chromium (o Ferdium usa) |
| Shim injetado em vez de API dos serviços | Os mensageiros não têm API para conta pessoal; o site já funciona | APIs oficiais, extensões |
| Não lidas pelo título quando possível | Zero dependência de DOM | Ler a lista em todos os sites |
| Sem IMAP no Gmail por API | Escopo de leitura do Gmail é "restrito" (auditoria paga) | Gmail API |
| Segredos fora das Chaves do macOS | Sem ID de equipe, cada versão pediria senha | Keychain |
| Sincronização pelo `appDataFolder` do Drive com cifra própria | Sem servidor próprio; escopo não restrito | Servidor do Papeo |
| Atualização com clique por padrão; sozinha só com o sim da pessoa (spec 10, R8) | A pessoa escolhe a hora de reiniciar; quem esquece de atualizar pode deixar por conta do Papeo, que só instala quando nada se perde | Atualização silenciosa para todos |
| NSIS só (sem MSI) no Windows | O atualizador não mistura formatos | MSI + NSIS |
| Arquivos do Nextcloud sem sincronização própria | O cliente oficial já sincroniza com arquivos sob demanda (Cloud Files API/File Provider); um motor próprio arriscaria perder dados | Pasta sob demanda feita pelo Papeo |
| `papeo-core` sem Tauri | Testes rodam em qualquer máquina | Tudo no crate do app |
| Confirmação de entrega pedida só quando o servidor anuncia `DSN`; sem isso, envia sem o pedido e avisa depois (spec 61) | O envio não pode falhar nem esperar por causa de um extra; a medição mostrou provedores grandes sem a extensão | Perguntar antes de enviar; recusar o envio |
| Etiqueta do Talk com cópia própria do texto, vinda da tela (spec 60) | O Talk não guarda mensagens no computador; a cópia vale sem conexão e a janela do app já mostra a mensagem; o servidor só é ouvido para apagar ou atualizar a cópia | Buscar a mensagem no servidor a cada etiqueta; guardar só o número da mensagem |
| MP3, AAC e WAV pelo `symphonia`, só com esses formatos ligados, e conversão de taxa própria (spec 59) | Rust puro, sem compilador C; lê o que o Talk e o e-mail trazem; a conversão em fluxo mantém a memória fixa | FFmpeg ou bibliotecas em C (compilador no build e no clippy cruzado), um crate de conversão de taxa a mais, aceitar só Opus |
| Transcrição com Whisper em Rust puro (`candle`), só processador, em processo separado, com o modelo baixado à parte (spec 58) | Nenhum compilador C no build nem no clippy cruzado do macOS; o instalador não carrega centenas de MB de modelo; áudio de fora não derruba o app | `whisper.cpp` (exige `cmake` e `clang`), serviço na nuvem (o áudio sairia do computador), modelo dentro do instalador, placa de vídeo (fica para depois de medir em máquinas reais) |
| Tradução estilo gettext (frase em português como chave) | Sem inventar nomes de chave para ~1500 frases; sem tradução, mostra o português | Chaves abstratas (`settings.theme.label`), biblioteca de i18n |

## 14. Riscos e dívida técnica

| # | Risco | Efeito | Mitigação atual / proposta |
|---|---|---|---|
| 1 | Seletores de DOM dos sites mudam | Resposta rápida, contador, busca e "desconectado" param em silêncio | Testes do shim com DOM falso; diagnóstico dos sites ([spec 14](specs/14-diagnostico-dos-sites.md)): esconde "Responder" quando o site muda e mostra o estado em Configurações → Sistema |
| 2 | Muita coisa só verificada por compilação no Windows | Defeito chega a quem usa | `clippy-windows.yml` a cada push; Autoteste no Windows a cada versão |
| 3 | Valor de enum desconhecido em `services.json` | Voltar de versão esconde o serviço ou as configurações que não entende; o que mudar nessa sessão não fica | Carga campo a campo; o arquivo não é gravado por cima (revisão 2026-12) |
| 4 | `spawn_maintenance` concentra muitas responsabilidades | Difícil de testar e de mudar | **Proposta:** dividir em tarefas com intervalos próprios |
| 5 | Arquivos grandes: `commands.rs`, `App.svelte`, `mail.rs`/`mailbox.rs` do núcleo | Conflitos e revisão difícil | **Proposta:** dividir por assunto (`Settings.svelte` e `MailReader.svelte` divididos na spec 39) |
| 6 | Trabalho lento segurando lock, thread principal ou runtime | Travadas curtas com muitas contas | [Spec 15](specs/15-fluidez.md): medição de memória em lote, nome de download e junção da sincronização fora do lock, backup em `spawn_blocking`. Restam gravações pequenas do estado nos comandos `async` |
| 7 | `devMock.ts` pode divergir do backend | Interface testada contra um backend que não existe | Teste de ACL cobre os nomes; **possível:** conferir as formas do `Snapshot` |
| 8 | `organizer.json` inválido: se renomear falhar, o vazio grava por cima | Perda das tarefas num disco problemático | **Possível:** mesmo cuidado do `load_guarded` |
| 9 | Parâmetros do Argon2 vêm do `meta.json` na nuvem (com limites mínimos baixos) | Quem conseguisse escrever no `appDataFolder` enfraqueceria a derivação | **Possível:** piso igual ao padrão |
| 10 | Sem testes de componentes Svelte | Regressão visual só aparece no uso | `svelte-check`, capturas no mock |
| 11 | Chamadas do WhatsApp (spec 53) por biblioteca não oficial, sem Opus e sem qualificação dela no Windows e no macOS; eco depende do cancelamento da webview cobrir o Web Audio | Chamada sem som, começo cortado ou eco sem fone | Testes de voip da biblioteca rodados no Windows; problemas aparecem na barra e encerram a chamada; atender pelo site continua; P3 e P5 da spec 53 com conta real |

## 15. Qualidade

| Gate | Onde |
|---|---|
| `cargo fmt --all -- --check` | local |
| `cargo test -p papeo-core` (≈ 92 testes), `-p papeo-office`, `-p papeo-pdf`, `-p papeo-whatsapp`, `-p papeo-speech` e `cargo test -p papeo --lib` | local, Autoteste |
| clippy `-D warnings` macOS | local |
| clippy `-D warnings` Windows (com e sem `selftest`) | `clippy-windows.yml` (push na `main` e PRs) |
| `pnpm check`, `pnpm build`, `pnpm test` (scripts Node: shim, voz, e-mail, diagnóstico dos sites, ACL, tarefas, datas, notas, respostas prontas, índice das configurações, cartões do Início, PDF, idioma e conversas do leitor) | local, Autoteste |
| Autoteste no app (`--features selftest`): links, não lidas, prévia, anexo; e-mail com IMAP/SMTP falsos sob TLS (certificado feito na hora, `rustls`/`rcgen` só na feature; o app confia nele só no autoteste; senhas e chaves na memória): não lidas por pasta (40), busca global (47), adiantamento sem marcar lidas (42/49), fila de desfazer cifrada (16), agendado, dúvida e falha (41) | `selftest.yml` (macOS e Windows), antes de cada versão |

Uma versão é uma tag `v*`: cria o rascunho e roda, ao mesmo tempo, o
Autoteste e os builds (macOS universal assinado, que serve a arm64 e x64,
e Windows NSIS). Com o Autoteste e os builds verdes, confere o
`latest.json` com as 3 plataformas, junta as notas de
`release-notes/<versão>.md` (`notes`) e `release-notes/en/<versão>.md`
(`notesEn`, spec 20) e faz a atestação.

## 16. Glossário

- **Conta / serviço:** uma entrada da barra lateral (um site com sessão
  própria).
- **Shim:** `notification_shim.js`, o script injetado nos sites.
- **Hibernar:** fechar a webview de uma conta para liberar memória
  (`Sleeping`).
- **Snapshot:** estado completo enviado à interface, com `rev`.
- **Capability:** lista de comandos que uma webview pode chamar (ACL do
  Tauri).
- **Vigia:** thread IMAP que avisa e-mails novos com o site hibernado.
- **Leitor:** cliente de e-mail próprio do Papeo, por IMAP.
