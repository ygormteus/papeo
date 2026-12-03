# 48 — Copiar diagnóstico

- **Estado:** implementada (conferência no app nativo pendente)
- **Versão:** 0.23.0
- **Relacionadas:** 05 (bloqueio e privacidade), 10 (atualizações), 14
  (diagnóstico dos sites), 20 (idioma)

## Problema

Quando algo falha, quem usa o Papeo descreve o problema de memória, e quem
dá suporte precisa perguntar a versão, o sistema e o que está ligado. O
único relatório que existe ("Copiar relatório", spec 14 R4) só traz os
pontos de apoio dos sites. Mandar prints ou arquivos de configuração é
pior: o `services.json` tem nomes de contas, endereços e servidores. Falta
um texto único, seguro para colar num e-mail ou numa conversa, que a pessoa
veja inteiro antes de copiar.

## Fora do escopo

- Enviar o diagnóstico para qualquer lugar (nada sai do computador; a
  pessoa cola onde quiser).
- Registro permanente de eventos em disco (log em arquivo) e telemetria.
- Capturas de tela, despejo de memória ou cópia dos arquivos de
  configuração.
- Diagnóstico de rede ou testes ativos (não abre conexão, não recarrega
  site, não acorda conta hibernada).
- Editar o relatório na pré-visualização.

## Requisitos

### Geração e uso

- **R1.** O Papeo deve ter, em Configurações → Sistema → Diagnóstico dos
  sites, o botão "Copiar diagnóstico" (no lugar do "Copiar relatório") e a
  mesma ação na paleta de comandos.
- **R2.** Quando a pessoa acionar "Copiar diagnóstico", o Papeo deve mostrar
  uma pré-visualização com o texto completo, só leitura e rolável, e não
  deve copiar nada antes de a pessoa clicar em "Copiar".
- **R3.** Quando a pessoa clicar em "Copiar", o Papeo deve pôr na área de
  transferência exatamente o texto mostrado e confirmar ("Copiado").
- **R4.** O Papeo deve oferecer, na mesma pré-visualização, "Salvar em
  arquivo…": diálogo do sistema, arquivo `.txt` com exatamente o texto
  mostrado, sem gravar em pasta nenhuma sem a pessoa escolher.
- **R5.** Esc ou "Fechar" deve fechar a pré-visualização sem copiar nem
  gravar; a pré-visualização deve funcionar por teclado, com foco inicial no
  botão "Copiar" e rótulos acessíveis.

### O que entra (lista fechada)

- **R6.** O relatório deve começar com a linha `papeo-diagnostico 1`
  (versão do formato) e ter seções com linhas `chave=valor`, em ASCII, com
  as chaves e os valores de código sempre iguais nos dois idiomas.
- **R7.** Seção `app`: versão do Papeo, tipo de build (release ou
  desenvolvimento) e tempo desde que o app abriu, em minutos.
- **R8.** Seção `sistema`: macOS ou Windows, versão do sistema, arquitetura,
  versão do WebView (WKWebView/WebKit no macOS, WebView2 no Windows), idioma
  da interface (`pt`/`en`) e aparência (claro/escuro).
- **R9.** Seção `config`: só estas preferências, como booleano, número ou
  opção fixa: fechar para a bandeja, abrir escondido, prévia de
  notificação, proteger a tela, bloqueio ligado (sim/não, sem o método),
  aparência, verificação de atualizações ligada, limite de memória
  (`reloadAboveMb`), destino dos links, modo de anexos, captura de voz,
  modo (trabalho/pessoal), dormir fora do modo, moldura da conta, modo de
  diagnóstico, escrita de e-mail (`mailCompose`), tempo de desfazer, resumo
  do silêncio, contagem de uso ligada e idioma.
- **R10.** Seção `contas`: o total e, para cada conta, na ordem da lista e
  numerada `conta1`, `conta2`… (a numeração não é o nome nem o `id`): tipo
  de site (WhatsApp, Gmail, Outlook, e-mail, personalizado…), carregada ou
  hibernada, estado (`ok`, `sleeping`, `loggedOut`, `unresponsive`),
  notificações ligadas, silenciada (sim/não), em janela separada, leitor de
  e-mail ligado, código do estado do e-mail (`connecting`, `ok`, `offline`,
  `auth`, `noPassword`…, sem o texto de detalhe), memória em MB arredondada
  e os pontos de apoio da spec 14 com seus estados.
- **R11.** Seção `atualizacoes`: resultado da última consulta (`nunca`,
  `ok`, `falhou:<código>`), há quantos minutos e se há versão nova
  disponível (sim/não, sem endereço).
- **R12.** Seção `erros`: até os 30 eventos mais recentes desde que o app
  abriu, cada um com há quantos minutos, a área (`updater`, `mail`, `pdf`,
  `sync`, `talk`, `drive`, `sheet`, `site`) e um código fixo do próprio
  Papeo (por exemplo `pdf-worker-failed`, `imap-offline`,
  `update-check-failed`).

### O que nunca entra

- **R13.** O relatório nunca deve conter: nome, apelido, cor, emoji,
  `id` ou `session` de conta; nome de conversa, assunto, remetente,
  destinatário, texto, rascunho, resposta rápida, nota, tarefa ou nome de
  arquivo e de anexo; endereço de e-mail, usuário de IMAP/SMTP, servidor,
  porta, URL, domínio ou IP; senha, PIN, token, chave ou autor das
  anotações de PDF; pasta de downloads ou qualquer caminho de arquivo;
  nome do usuário do sistema ou do computador; texto livre de mensagem de
  erro.
- **R14.** O Papeo deve montar o relatório só a partir de campos listados
  (R7 a R12), copiados um a um para uma estrutura própria
  (`papeo_core::diagnostic::ReportInput`), e não por serialização de
  `Settings`, `Service` ou `ServiceView`; um campo novo nessas estruturas
  não deve entrar no relatório até ser listado de propósito.
- **R15.** Antes de mostrar, o Papeo deve varrer o texto pronto e trocar por
  `[removido]` tudo que casar com: o nome do usuário e do computador, a
  pasta pessoal, qualquer nome, `id`, endereço, usuário e servidor das
  contas cadastradas, a pasta de downloads, e padrões de e-mail, URL,
  `host:porta`, IPv4/IPv6, caminho (`C:\`, `\\`, `/Users/`, `/home/`) e
  `svc-<hex>`; e deve mostrar na pré-visualização quantos trechos foram
  removidos.
- **R16.** O buffer de erros recentes deve guardar só área, código fixo e
  horário, e nunca texto de erro, caminho, endereço ou nome; um código que
  não esteja na lista conhecida deve ser gravado como `unknown`.

### Efeitos e limites

- **R17.** Gerar o relatório não deve abrir conexão de rede, gravar em disco
  (fora de "Salvar em arquivo…"), recarregar ou acordar conta, mudar
  configuração nem alterar o estado dos sites.
- **R18.** O buffer de erros recentes deve ficar só na memória (máximo de 30
  eventos, o mais antigo sai), recomeçar ao abrir o app, e não entrar no
  backup nem na sincronização.
- **R19.** Enquanto o app estiver bloqueado (spec 05), o Papeo deve recusar
  o comando e não oferecer o botão; a tela `inert` já impede o clique.
- **R20.** O relatório deve ter no máximo 16 KB, listar até 50 contas (com
  `contas.omitidas=N` se passar) e ser gerado em até 1 s com 20 contas, sem
  travar a interface.
- **R21.** O texto da interface (botão, título, avisos, "N trechos
  removidos", "Copiado") deve seguir o idioma do Papeo (spec 20) e o tema do
  app, com a frase "O relatório não leva nomes de contas, conversas,
  endereços nem caminhos."

## Perguntas

Respondidas pelo Ygor em 2026-12-02: valem as recomendações, salvo
decisão anotada no item.

- [x] **Onde fica o botão (R1).** Recomendado: só em Configurações →
  Sistema, trocando o "Copiar relatório" da spec 14 (R4 daquela spec passa a
  apontar para esta), mais a entrada na paleta; sem botão na barra do topo.
- [x] **Salvar em arquivo (R4).** Vale a pena além de copiar? Recomendado:
  sim; é barato (diálogo do sistema como em `pdf_save_copy`) e ajuda quando
  a área de transferência é bloqueada pelo sistema.
- [x] **Erros recentes (R12).** Incluir? Recomendado: sim, só com códigos
  fixos (R16): é o dado que mais ajuda e não carrega nada pessoal. Exige
  pontos de registro novos (`updater.rs`, `mail.rs`, `pdf.rs`, `sync.rs`);
  hoje os erros só saem em `eprintln!`.
- [x] **Última consulta de atualização (R11).** O app não guarda esse
  resultado hoje. Recomendado: guardar em memória (resultado e horário) em
  `updater::check`.
- [x] **Idioma do relatório (R6).** Rótulos no idioma do app ou
  neutros? Recomendado: `chave=valor` neutro e igual em pt e en, para quem
  lê o relatório não depender do idioma de quem o gerou; só a interface é
  traduzida.
- [x] **Memória por conta (R10).** Incluir? Recomendado: sim, em MB
  arredondados para 10 (reaproveita `memory::report`); ajuda a achar conta
  pesada e não identifica ninguém.
- [x] **Hora dos erros (R12).** Relativa ("há 12 min") ou absoluta?
  Recomendado: relativa (a hora absoluta mais o fuso dá pistas de onde a
  pessoa está).
- [x] **Pré-visualização editável.** Recomendado: não (só leitura); quem
  quiser tirar algo apaga depois de colar, e o texto já passa pela lista
  fechada.
- [x] **Log em arquivo (fora do escopo).** Recomendado: não criar; o buffer
  em memória basta e evita guardar dados em disco.

## Design

- **Estado atual (conferido no código):**
  - `src/lib/Settings.svelte` (seção `s-diagnostics`, função `copyReport`)
    chama `probeReport(version, services)` de `src/lib/api.ts` e copia com
    `navigator.clipboard.writeText`; o texto traz só versão e pontos.
  - `Snapshot` (`src-tauri/src/state.rs`) traz `app_version`,
    `ServiceView` (`loaded`, `status: ServiceStatus`, `mail_status:
    MailStatus`, `probes`, `detached`, `reader`) e `settings: Settings`
    (`crates/papeo-core/src/settings.rs`, com `downloads_dir`,
    `quick_replies`, `annotation_author`, que **nunca** entram).
    `MailStatus::Offline { detail }` leva texto livre: só o código sai.
  - `src-tauri/src/memory.rs` (`report`) já mede cada conta e o app;
    `sysinfo` 0.40 (feature `system`) já é dependência do app.
  - Não há arquivo de log: os erros saem por `eprintln!` (por exemplo
    `lock.rs`, `organizer.rs`, `mail.rs`). Nenhum componente guarda os erros
    recentes.
  - Atualizações: `updater.rs` (`check`, `tick`) não guarda o resultado.
- **Módulos:**
  - `crates/papeo-core/src/diagnostic.rs` (novo, puro e testável):
    `ReportInput` (só tipos simples: texto de código fixo, números,
    booleanos), `build(&ReportInput) -> String` (R6–R12, R20), `scrub(text,
    &Identity) -> (String, usize)` (R15), `ErrorCode` (lista fechada, R16).
    Sem dependência nova: a varredura de padrões é escrita à mão (não há
    `regex` no workspace).
  - `src-tauri/src/diag.rs` (novo): buffer em memória (`Mutex` próprio
    sobre `papeo_core::diagnostic::ErrorRing`, `VecDeque` de 30; o anel
    ficou no núcleo para os testes `ring_keeps_30_newest` e
    `record_never_stores_text` rodarem com `cargo test -p papeo-core`) com
    `record(area, code)`; coleta o `ReportInput` do
    estado (cópia de campos sob o lock do estado, que é solto antes de
    medir memória ou chamar o sistema), a versão do WebView
    (a API do Tauri não a expõe: no Windows, `webview2-com`
    `GetAvailableCoreWebView2BrowserVersionString`, como `memory.rs` já usa o
    WebView2; no macOS, a versão do WebKit pelo sistema; confirmado na
    tarefa 2: `tauri::webview_version()` faz as duas coisas, sem dependência
    nova), a do sistema (`sysinfo::System`), e monta
    a `Identity` (nome do usuário e do computador, pasta pessoal e todos os
    nomes, `id`s, endereços e servidores das contas) só para a varredura do
    R15, sem guardá-la.
  - Pontos de registro (R12), com códigos fixos: `updater.rs` (consulta
    falhou, instalação falhou), `mail.rs` (mudança para `Offline`/`Auth`),
    `talk.rs` (idem no Talk), `pdf.rs` (`worker.fail`), `sync.rs` (falha
    de sincronização). Podem crescer
    depois, sempre por código.
  - `updater.rs`: guardar em memória o resultado da última consulta (R11).
  - Interface: `src/lib/DiagnosticDialog.svelte` (usa `Modal.svelte`),
    botão em `Settings.svelte` no lugar de `copyReport`, entrada na paleta;
    `probeReport` em `api.ts` sai (e seus textos em
    `src/lib/i18n/en/settings.ts`); frases novas com `t`/`tk` e catálogo en.
- **Dados persistidos:** nenhum. Nada novo em `Settings`, `services.json`,
  backup ou sincronização; o buffer de erros recomeça a cada abertura
  (como o estado dos pontos, spec 14 R8).
- **Comandos e permissões:** `diagnostic_report` (devolve o texto já
  varrido e o número de trechos removidos) e `diagnostic_save(text)`
  (diálogo de salvar, `.txt`, teto de 64 KB, recusa texto maior) em
  `COMMANDS` (`src-tauri/build.rs`) e só na capability `default` (janela
  principal); não entram em `services` nem em `popover`, `pdf`, `sheets`.
  `api.ts` e `devMock.ts` (com um texto de exemplo para `pnpm dev`). A cópia
  usa `navigator.clipboard`, como o botão de hoje (sem plugin novo).
  `diagnostic_save` grava o texto recebido, não o regenera, para valer o
  "exatamente o mostrado" (R4); por isso passa de novo pela varredura do
  R15 no backend antes de gravar.
- **Concorrência:** nada de `AppState::lock()` durante `memory::report`,
  versão do WebView, diálogo ou escrita; o estado é copiado sob o
  lock e solto antes. O comando é `async` e roda fora da thread principal.
  O buffer tem mutex próprio e `record` nunca espera outro lock.
- **Segurança e privacidade:** nenhum site remoto alcança os comandos (ACL);
  três barreiras: lista fechada de campos (R14), códigos fixos nos erros
  (R16) e varredura final (R15), cada uma com teste de "canário" (valores
  conhecidos plantados em contas, configurações e erros que não podem
  aparecer). Mesmo assim a pré-visualização existe para a pessoa conferir
  (R2). Nada vai ao disco sem "Salvar em arquivo…".
- **Plataformas:** padrões de caminho dos dois sistemas na varredura; versão
  do WebView por plataforma (R8); no macOS a versão do sistema vem do
  `sysinfo`, sem o nome do computador.
- **Arquitetura:** acrescentar `diag.rs`, `diagnostic.rs` e os dois comandos
  ao `sdd/arquitetura.md`; atualizar a spec 14 (R4 e a tarefa 4) para
  apontar para esta.

## Tarefas

1. [x] `papeo_core::diagnostic`: `ReportInput`, `build`, `scrub`,
   `ErrorCode` (R6–R16, R20) — testes `report_has_only_listed_fields`
   (canários em todos os campos de `Settings` e `Service`),
   `scrub_removes_email_url_host_ip_path_and_user`,
   `unknown_error_code_becomes_unknown`, `report_stays_under_16_kb`.
2. [x] `diag.rs` e pontos de registro, resultado da última consulta de
   atualização (R11, R12, R16, R18) — testes `ring_keeps_30_newest`,
   `record_never_stores_text`.
3. [x] Comandos `diagnostic_report` e `diagnostic_save`, ACL e bloqueio
   (R3, R4, R17, R19) — autoteste: bloqueado recusa, a janela de site não
   alcança, o relatório gerado não contém os canários do autoteste.
4. [x] Interface: `DiagnosticDialog`, botão, paleta, i18n pt/en, teclado
   (R1, R2, R5, R21) — `pnpm check`, `pnpm build`, `pnpm test` e matriz
   visual no mock (1280×800 e 390×844, claro e escuro, pt e en).
5. [x] Atualizar spec 14 e `sdd/arquitetura.md` (§12 comandos) e remover
   `probeReport`.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R2, R5, R21 | `pnpm check` (0); mock `?demo` no navegador (2026-12-02): botão em Sistema → Diagnóstico dos sites e item "Copiar diagnóstico" na paleta; pré-visualização com foco inicial em "Copiar", textarea só leitura e rolável, "1 trecho removido", Esc fecha; 1280×800 escuro e 390×844 claro; interface em inglês no mock (pt pelo teste de catálogo) | não verificado | não verificado (app nativo) |
| R3, R4 | mock: Enter em "Copiar" mostra "Copiado" (cópia de `report.text`); "Salvar em arquivo…" grava o texto recebido depois de nova varredura (leitura de `diag.rs`); autoteste não escrito | não verificado | não verificado |
| R6–R12 | `cargo test -p papeo-core diagnostic` (9 testes, 0); conferência do texto no app nativo pendente | não verificado | não verificado |
| R13–R15 | `report_has_only_listed_fields`, `scrub_removes_email_url_host_ip_path_and_user`, `config_never_carries_free_text`, `vocabulary_covers_report` (canários em `Settings` e `Service`) | — | — |
| R16, R18 | `ring_keeps_30_newest`, `record_never_stores_text`, `unknown_error_code_becomes_unknown`; buffer só em `static` de `diag.rs` | — | — |
| R17 | leitura do código: `diagnostic_report` só lê estado, `memory::report`, `webview_version`, `sysinfo` e tema; nenhuma escrita, rede, recarga ou mudança de configuração | — | — |
| R19 | `ensure_unlocked` nos dois comandos (e de novo antes de gravar); diálogos fecham com `snap.locked`; autoteste do bloqueio não escrito | não verificado | não verificado |
| R20 | `report_stays_under_16_kb` (80 contas → 50 no máximo, `omitidas`); tempo com 20 contas não medido no app | não verificado | não verificado |
