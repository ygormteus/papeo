# Contribuindo com o Papeo

O Papeo é feito em Rust com [Tauri 2](https://tauri.app) e interface em Svelte 5. Cada serviço abre na webview nativa do sistema (WKWebView no macOS, WebView2 no Windows) em vez de um Chromium embutido, com sessão isolada por conta.

## Pré-requisitos

- [Rust](https://rustup.rs) estável, versão 1.92 ou superior
- Node 24 e pnpm 10
- macOS: Xcode Command Line Tools (`xcode-select --install`)
- Windows: [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) e WebView2

Detalhes por sistema em [Tauri — Prerequisites](https://tauri.app/start/prerequisites/). Linux ainda não é suportado.

## Rodar

```sh
pnpm install
pnpm tauri dev      # app nativo com hot reload
pnpm dev            # só a interface no navegador, com backend simulado (http://localhost:1420)
```

`http://localhost:1420/?demo` carrega dados fictícios (usados nas capturas do README: em português em `assets/screenshots/`, em inglês em `assets/screenshots/en/`; ao mudar o `README.md`, atualize também o `README.en.md`).

## Checagens

Rode antes de abrir um PR:

```sh
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
cargo test -p papeo-core        # modelo e persistência (roda em qualquer SO)
cargo test -p papeo-office      # planilhas: leitura e gravação sem perdas (roda em qualquer SO)
pnpm check                      # tipos do frontend (svelte-check)
pnpm test                       # shim de notificações injetado nos sites
pnpm build                      # build da interface
pnpm perf:ui                    # política de pré-carga e JS por janela no build
```

### Medir desempenho no Windows

Depois de `pnpm build`, rode `cargo run -p papeo --features selftest -- --perf`.
O autoteste usa a interface de produção, um perfil temporário e páginas HTTP
locais. Deixe a janela visível, sem interagir. Não precisa de conta real.

- `interface_ms` vai da entrada do aplicativo até detectar a interface montada.
  A detecção por consulta periódica pode acrescentar cerca de 150 ms.
- `abrir_lote_ms` mede a abertura das contas adicionais até as páginas
  carregarem. Os lotes acrescentam 1, 4 e 5 contas, chegando a 1, 5 e 10.
- Após 2 s de estabilização, `cpu_pct` mede 5 s de repouso (100% equivale
  a um núcleo lógico, processos encerrados antes da segunda leitura ficam
  fora da estimativa). `ram_mib` soma a memória residente da árvore do
  autoteste, incluindo a interface. Páginas compartilhadas podem contar
  mais de uma vez.
- `mediana_relatorio_us` é a mediana de sete consultas do relatório do app,
  em microssegundos. O autoteste falha se faltar a medição de alguma conta.

O `--perf` também testa o descarte de sites pelo Equilibrado e pelo
Economia e a reabertura de um site. Adianta em 65 s apenas o último uso
das contas de teste. No Windows, lê os níveis de memória dos controladores
e confere que um site oculto executa JavaScript. Também separa e devolve
uma conta ativa e outra hibernada. Confere se o site sob demanda ficou
adormecido até sua abertura explícita e se a inatividade recomeçou.

No Windows, compare `--profiles-separate` e `--profiles` em execuções
separadas do mesmo binário de autoteste. Ambas usam o fluxo do Tauri 2.13
com dez contas temporárias na mesma origem local. A primeira abre dez pastas
e a segunda usa perfis nomeados no mesmo ambiente do WebView2. O teste
confere os processos, a memória, cookies, localStorage e IndexedDB antes
e depois de reabrir uma conta e de remover apenas uma sessão.

Para experimentar os perfis no Windows, defina `PAPEO_EXPERIMENTAL_PROFILES=1`
somente no processo do Papeo. A opção afeta contas novas com WebView2 102
ou superior. Remova a variável para voltar a criar contas com pasta própria.
O campo `webviewProfile` guarda a escolha de cada conta. Os dados existentes
permanecem onde estão. Uma conta criada com perfil nomeado exige um runtime
compatível e confirmação do nome antes de carregar o site. O rateio de RAM
entre os perfis é aproximado. Use o total da árvore para comparar os modos.

Compare rodadas no mesmo computador e perfil de compilação, sem builds
concorrentes. Páginas locais isolam o custo do Papeo e do WebView2. Sites
com sessões reais têm cargas próprias. Deixe `PAPEO_SELFTEST_ID` sem
definir. O autoteste usa essa variável internamente para distinguir o
processo filho que abre o app do pai que cria e remove a pasta temporária.

## Design e especificações

A arquitetura está em [`sdd/arquitetura.md`](sdd/arquitetura.md). Recurso
novo ou mudança de comportamento começa por uma especificação em
[`sdd/specs/`](sdd/specs/README.md) (requisitos → design → tarefas →
verificação); o passo a passo está em [`sdd/README.md`](sdd/README.md).

## Estrutura

| Caminho | Conteúdo |
|---|---|
| `src/` | Interface (Svelte 5 + Vite): barra lateral, topbar, Início, Configurações, diálogos; `Popover.svelte` é a mini janela da barra de menus/bandeja |
| `src-tauri/src/` | App nativo: `webviews` (serviços), `commands` (interface), `notify` (sites), `downloads`, `memory`, `tray`, `popover` (mini janela), `reply` (resposta rápida), `notifications` (notificações nativas com "Responder"), `menu` (macOS), `lock`, `updater`, `sessions`, `state` |
| `src-tauri/src/notification_shim.js` | Script injetado nos sites: notificações, sinal de vida, abrir conversa e resposta rápida |
| `src-tauri/capabilities/` | Permissões da interface (`default`), da mini janela (`popover`) e dos sites (`services`) |
| `crates/papeo-core/` | Modelo, configurações, `services.json`, backup e regras puras, sem dependência do Tauri |

## Regras importantes

- **Não segure o lock do estado** (`AppState::lock()`) durante `add_child`, `is_focused`, `with_webview` com espera ou métodos de bandeja/menu: eles esperam a thread principal e causam deadlock.
- **Comando novo** precisa entrar em `COMMANDS` (`src-tauri/build.rs`), na capability certa e no mock (`src/lib/devMock.ts`).
- **Webviews `svc-*` são sites remotos:** só `service_notify` e `service_status` na capability `services`; o backend identifica o serviço pelo rótulo da webview.
- **`id`/`session` de serviço** só no formato gerado pelo app (viram rótulo de webview e nome de pasta).
- Mudanças em `services.json` (`crates/papeo-core/src/store.rs`, `settings.rs`) precisam continuar lendo arquivos antigos; cubra com teste. Um tipo de serviço novo (ex.: Discord na 0.2.0) não é lido por versões anteriores: quem voltar de versão perde a lista (o arquivo fica salvo como `.corrompido`).

## Modelo de segurança

- **ACL de comandos.** Todos os comandos passam pelo manifesto de `src-tauri/build.rs`. A interface (`ui`) recebe os comandos pela capability `default`; a mini janela (`popover`), só ler o estado, responder, abrir o app, não perturbe, bloquear e ver/concluir os próximos lembretes. Os sites recebem **apenas** `service_notify` e `service_status`, então um site não fala em nome de outro nem aciona outros comandos.
- **Resposta rápida.** O Papeo pede ao script injetado (`__papeoReply`) para abrir a conversa exata, conferir o nome no cabeçalho, escrever no campo do próprio site e enviar; nunca escreve por cima de um rascunho, recusa nomes de conversa repetidos e tem prazo: depois dele (ou se o Papeo cancelar) nada é escrito nem enviado, para uma nova tentativa não duplicar a mensagem. Como o site roda no mesmo contexto do script, ele poderia forjar o resultado "enviado" (efeito: só uma entrada errada nas conversas recentes, na memória); o texto só é entregue se a página aberta for do próprio site do serviço. O andamento é lido da página (`eval_with_callback`), sem comando novo para os sites. Só WhatsApp e Telegram, só desbloqueado e, na notificação, só se a prévia não estiver oculta. As conversas recentes ficam só na memória.
- **Origem.** Notificações, "desconectado" e microfone/câmera só valem quando a página aberta é do próprio site do serviço (`same_site`, comparação aproximada de domínio).
- **Arquivos.** Nomes de download passam por `safe_file_name` e nunca sobrescrevem arquivos existentes.
- **CSP** da interface em `src-tauri/tauri.conf.json`: só recursos locais e IPC.
- **Tarefas e anotações.** Ficam em `organizer.json`; o conteúdo só vai para a interface com o app desbloqueado (evento próprio; o estado geral leva só contagens). O site informa só o nome da conversa aberta, pelo sinal de vida. Lembretes seguem a prévia escolhida e escondem o texto com o app bloqueado.
- **Sincronização (Google Drive).** Login de app de computador (navegador do sistema, retorno em `127.0.0.1`, PKCE), escopo `drive.appdata`: o Papeo só vê a pasta oculta dele no Drive. Tudo é cifrado antes de sair (XChaCha20-Poly1305, chave por Argon2id da frase-senha com sal comum à conta em `meta.json`, que também guarda uma prova cifrada para conferir a frase). Cada computador grava só o próprio arquivo (`device-<id>.json`, nome do arquivo amarrado ao conteúdo cifrado) e lê os outros; a junção é por registro (`updatedAt` mais novo; anotação mudada nos dois lados guarda as duas versões). Registros apagados somem de vez em 90 dias; por isso o arquivo de um computador que não grava há mais de 80 dias entra na junção uma última vez e sai da nuvem (com mais de 88, só sai), e um computador que volta depois de mais de 80 dias esquece o que não mudou desde a última sincronização e não existe mais nos outros (só se todos os arquivos foram lidos). Reconectar depois de muito tempo desconectado começa sem base: o que esse computador tinha volta para todos. Rodadas e comandos da sincronização passam por uma trava assíncrona (um de cada vez); com dois `meta.json`, vale o mais antigo. O token de renovação e a chave (não a frase) ficam em `sync.json` (0600) na pasta local do app, fora do chaveiro do sistema e da trava do app (limitação conhecida). Prioridade por registro: escritas automáticas (lembrete já avisado) também contam como mudança.

Limites conhecidos: os dados das sessões não têm criptografia própria (use FileVault/BitLocker); o backup é um JSON legível (sem logins nem conversas); notificações disparadas pelo service worker do site (push) não passam pelo Papeo; a resposta rápida depende dos seletores do WhatsApp Web/Telegram Web (se o site mudar, o Papeo avisa e oferece abrir a conversa). No macOS, "Responder" na notificação só existe no app instalado (`.app`); fora dele as notificações usam o plugin, sem resposta.

## Onde ficam os dados

| Sistema | Pasta |
|---|---|
| macOS | `~/Library/Application Support/io.github.ygormteus.papeo/` (sessões no armazenamento do WebKit, por conta) |
| Windows | `%APPDATA%\io.github.ygormteus.papeo\` |

`services.json` guarda serviços e configurações; `organizer.json`, tarefas e anotações; `sessions/<id>/`, logins, cookies e cache de cada conta. Com a sincronização ligada, `sync.json` fica na pasta local do app (no Windows, `%LOCALAPPDATA%`).

No macOS, `webcrypto-master.key` (permissão 0600) guarda a chave com que o WebKit cifra as chaves criptográficas dos sites (o login do WhatsApp Web). Por padrão o WebKit a guardaria nas Chaves, liberada só para o build exato do app: sem assinatura com ID de equipe da Apple, cada atualização pediria a senha das Chaves. O Papeo a entrega pelo delegate privado `webCryptoMasterKey:` do `WKWebsiteDataStore` (macOS 15+; `src-tauri/src/webcrypto.rs`). Na primeira abertura com esse recurso, a chave antiga é lida uma vez das Chaves, para os logins continuarem valendo.

## Gerar instaladores

- **Local:** `pnpm build:local` gera para o sistema em uso, sem os pacotes de atualização. `pnpm tauri build` também gera os pacotes de atualização e exige a chave privada em `TAURI_SIGNING_PRIVATE_KEY` e `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
- **GitHub Actions:** rode o workflow **Build** manualmente (instaladores em **Artifacts**) ou crie uma tag `v*`, que gera um release em rascunho com `.dmg` (Apple Silicon e Intel) e `.exe` (Windows).
- **Assinatura:** macOS com um certificado autoassinado próprio do Papeo (sem notarização), o mesmo em todas as versões, para o macOS manter as permissões (microfone, câmera) depois de atualizar. Ele fica nos secrets `MACOS_SIGNING_CERTIFICATE` (.p12 em base64) e `MACOS_SIGNING_CERTIFICATE_PASSWORD`; a tag falha sem ele, e o workflow confere a impressão do certificado no app. Trocar de certificado faz o macOS pedir as permissões de novo uma vez. Builds locais e manuais sem o secret usam assinatura ad-hoc. Windows ainda sem assinatura. Com o repositório público, um job separado gera a atestação de procedência dos instaladores e dos pacotes de atualização.

Conferir um instalador baixado (com o [GitHub CLI](https://cli.github.com)):

```sh
gh attestation verify Papeo_0.24.0_universal.dmg -R ygormteus/papeo
```

## Sincronização: acesso ao Google

Sem as variáveis abaixo no build, o app mostra a sincronização como indisponível. Para ligar:

1. No [Google Cloud Console](https://console.cloud.google.com), crie um projeto e ative a **Google Drive API**.
2. Em **Google Auth Platform**, configure a tela de consentimento (tipo externo, nome Papeo) e adicione o escopo `https://www.googleapis.com/auth/drive.appdata`.
3. Em **Clientes**, crie um cliente do tipo **App para computador**.
4. Cadastre o ID e o segredo nos secrets do repositório `PAPEO_GOOGLE_CLIENT_ID` e `PAPEO_GOOGLE_CLIENT_SECRET` (o workflow os passa ao build). Para testar localmente, exporte as duas variáveis antes de `pnpm tauri dev` ou `pnpm build:local`.

Enquanto o app estiver em modo de teste no Google, só as contas cadastradas como testadoras (até 100) conseguem entrar, e o acesso expira em 7 dias. Para liberar a todos, publique o app na tela de consentimento; confira no console se o Google pede verificação para o escopo escolhido.

## Publicar uma versão

1. Atualize `version` em `package.json`, `src-tauri/tauri.conf.json` e nos dois `Cargo.toml`.
2. Escreva `release-notes/<versão>.md` (obrigatório) com as seções `## Novidades`, `## Melhorias` e `## Correções` e itens `- texto` (aceita `**negrito**` e `` `código` ``). Escreva para quem usa, não para quem programa. O app mostra essas notas antes de atualizar (pelo `latest.json`) e uma vez depois de atualizar (embutidas no build); o workflow também as coloca no texto do release, junto com `.github/release-template.md`.
3. Crie e envie a tag: `git tag v0.2.0 && git push origin v0.2.0`.
4. O workflow **Build** cria o release em rascunho com os instaladores, os pacotes de atualização e o `latest.json`, e confere se o `latest.json` tem as três plataformas. Se a conferência falhar, use **Re-run** só no job da plataforma que faltou e depois reexecute `check-updater-json`.
5. Revise e **publique** o rascunho. Só então os apps instalados enxergam a versão nova.

A chave privada das atualizações fica nos secrets do repositório; a pública, em `plugins.updater.pubkey` de `tauri.conf.json`. Sem a chave privada, os apps instalados deixam de aceitar atualizações.
