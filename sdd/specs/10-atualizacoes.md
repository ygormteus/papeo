# 10 — Atualizações

- **Estado:** entregue (0.1), retroativa; R8–R16 (atualizar sozinho) implementados, aprovados pelo pedido do usuário em 2026-12-09 (conferência no app nativo pendente)
- **Relacionadas:** 05 (bloqueio), 12 (repouso), 16 e 41 (envio de e-mail), 35–37 e 50 (documentos), 53 (chamadas)

## Problema

Quem esquece de atualizar fica várias versões atrás (um relato veio de
alguém seis versões atrás) e continua com defeitos já corrigidos. Atualizar
sem perguntar, porém, reinicia o app: não pode acontecer no meio de uma
chamada, de um e-mail escrito pela metade ou de um documento por salvar.

## Fora do escopo

- Voltar para a versão anterior depois de atualizar.
- Guardar e restaurar o que estava escrito e não enviado (por isso a
  instalação sozinha espera).
- Atualizar sozinho sem o sim da pessoa.
- Nos sites, detectar rascunhos fora do documento observado, em arquivos
  ou editores que o site removeu da página.
- No macOS, saber que outro programa está em tela cheia (filme,
  apresentação): só o Windows informa.

## Requisitos

- **R1.** Na primeira abertura, o Papeo deve avisar que procura versões
  novas e deixar desligar (Esc mantém ligado).
- **R2.** Onde a consulta estiver ligada, o Papeo deve consultar o
  `latest.json` dos Releases 60 s depois de abrir e depois periodicamente
  (1 h após uma falha), com tempo-limite de 30 s na consulta e 30 min no
  download.
- **R3.** (alterado) O Papeo só deve instalar com um clique da pessoa, ou
  sozinho onde ela tiver ligado "Atualizar sozinho" (R8–R15), e reiniciar em
  seguida.
- **R4.** O Papeo deve recusar pacotes sem a assinatura da chave pública do
  `tauri.conf.json`.
- **R5.** Quando a versão mudar, o Papeo deve mostrar "o que mudou" a partir
  de `release-notes/<versão>.md` (ou `release-notes/en/<versão>.md` com a
  interface em inglês, spec 20 R8).
- **R6.** Restaurar um backup não deve mudar a preferência de atualização
  deste computador.
- **R7.** No macOS, o Papeo deve tirar a marca de quarentena do app
  atualizado.

- **R8.** (novo) O Papeo deve oferecer três escolhas: não verificar, só
  avisar (padrão) e atualizar sozinho. "Atualizar sozinho" nunca vem ligado:
  só com o sim da pessoa, e desligar a verificação o desliga.
- **R9.** (novo) O aviso da primeira abertura (R1) deve trazer as três
  escolhas (Esc mantém "só avisar"). Quem já tinha respondido ao aviso
  antigo e mantém a verificação deve receber, uma única vez, a pergunta
  "Atualizar sozinho?" (depois do "o que mudou", nunca com o app bloqueado;
  Esc mantém "só avisar").
- **R10.** (novo) Onde "Atualizar sozinho" estiver ligado, o Papeo só deve
  instalar sem clique uma versão que este Papeo viu disponível há 24 horas
  ou mais (a hora da primeira vez fica guardada no computador; não vale a
  data do `latest.json`); sem conseguir guardar a hora, só avisa.
- **R11.** (novo) A instalação sozinha só deve começar num momento em que
  nada se perde: computador sem teclado nem mouse há 5 minutos (a tela
  apagada só vale onde o sistema não informa esse tempo); no Windows,
  nenhum outro programa em tela cheia ou em modo de apresentação; nenhuma
  planilha, PDF ou documento com mudanças, nenhuma gravação que ainda não
  chegou ao Nextcloud e nenhum editor de e-mail aberto em janela; nenhuma
  chamada tocando ou em curso no leitor do WhatsApp e nenhum site com
  microfone, câmera ou som em uso nos últimos 3 minutos; nenhum download em
  andamento; nenhum e-mail na espera do "desfazer" ou saindo (inclusive
  agendado); e nada escrito ou anexado por enviar: na interface (mensagem,
  arquivo, gravação, edição ou enquete, grupo e perfil em preenchimento no
  leitor do WhatsApp; mensagem ou arquivo no do Talk; e-mail aberto no
  editor) e, nos sites, texto no editor em foco ou em campo editado
  ainda presente na página nos últimos 3 minutos (spec 12, R13).
- **R12.** (novo) Depois de baixar, o Papeo deve conferir R11 de novo; se o
  momento passou, ou se a rede caiu na consulta ou no download, a
  instalação fica para a próxima vez, sem contar como falha, e a próxima
  tentativa espera 15 minutos. Se o `latest.json` trouxer outra versão, a
  espera de 24 horas recomeça com ela.
- **R13.** (novo) Se a janela estava escondida (na bandeja) na hora da
  instalação sozinha, o Papeo deve reabrir escondido; minimizada, reabre à
  vista.
- **R14.** (novo) Se a instalação sozinha falhar (pacote, assinatura,
  disco, instalador, ou a rede pela quarta vez seguida), então o Papeo deve
  manter o aviso de versão disponível, mostrar o motivo só nas
  Configurações e não tentar de novo antes de 6 horas.
- **R15.** (novo) A instalação sozinha deve valer o mesmo que a do clique:
  só pacote com a assinatura da chave pública (R4), nunca de um lugar que
  não pode ser trocado (cópia temporária do Mac, `.dmg`).
- **R16.** (novo) As Configurações devem mostrar a escolha e, com versão
  disponível e "Atualizar sozinho" ligado, o que vai acontecer com ela (a
  partir de quando, ou que espera o computador parar e não haver nada por
  enviar ou salvar); o botão de atualizar na hora continua. Enquanto algo
  de R11 durar (uma gravação que não chega ao Nextcloud, por exemplo), a
  espera continua e o botão é a saída.

## Perguntas

- [x] Quanto esperar depois de a versão aparecer? 24 horas (proposta da
  análise de 2026-12-09, aceita com "pode fazer tudo", Ygor). Muda só a
  constante `AUTO_AFTER_SECS`.
- [x] Contar as 24 horas de quando? Da primeira vez que cada Papeo vê a
  versão, não da `pub_date`: o `release.yml` grava o `latest.json` no
  rascunho, na compilação, e o rascunho pode ser publicado dias depois (a
  espera já teria passado); além disso a data não é assinada (revisão de
  2026-12-09).

## Design

- **Atualizar sozinho (R8–R16):**
  - `papeo_core::update` (puro, testado): `AutoFacts`, `auto_due`,
    `quiet`, `auto_ready` e as constantes (24 h, 5 min, 6 h, 15 min, 4
    quedas de rede).
  - `UpdatePrefs` ganha `auto` e `auto_asked` (`serde(default)`: arquivo
    antigo lê `false`; `ask_auto` vale para quem já tinha `noticeSeen`) e
    `chosen(check, auto?)`, a regra da escolha usada por `set_updates`.
    Como o resto de `settings.updates`, não muda ao restaurar um backup
    (R6).
  - `updater.rs`: `tick` só mede o momento com versão vencida; `facts` lê o
    sistema, as travas dos documentos, das chamadas e das filas de e-mail
    **antes** de pegar `AppState::lock()`; `auto_install` baixa
    (`Update::download`), confere de novo e instala (`Update::install`).
    `UpdateStatus::Available` ganha `seen` e `autoError`. No Windows o
    plugin encerra o processo dentro da instalação, sem o
    `RunEvent::Exit`: o `on_before_exit` grava antes o que o app só grava
    ao sair (uso e conversas do WhatsApp), também na instalação por clique.
  - `Inner.update_holds` (rótulos das webviews com algo por enviar; a que
    fechou sai da conta, a que recarregou começa solta),
    `update_auto_failed`, `update_auto_tried` e `update_auto_net_fails`, só
    na memória.
  - Sites: o `notification_shim.js` manda `draft` (sim ou não, nunca o
    texto) no `service_status`; `Health.draft_at` guarda a hora, como o
    `media_at`. `idle::presenting` (Windows:
    `SHQueryUserNotificationState`); `cloud_work::any_unsent`.
  - Comandos: `set_updates(check, auto?)` (o `auto` ausente mantém a
    escolha) e o novo `set_update_hold(hold)` (capability `default`;
    `api.ts`, `devMock.ts`); as webviews dos sites não alcançam nenhum dos
    dois.
  - Interface: `UpdateNotice.svelte` (aviso e pergunta),
    `settings/UpdatesSection.svelte`, `updateHold.ts` (`holdUpdate` nos
    leitores de e-mail, Talk e WhatsApp).
  - Arquivo `update-hidden` ao lado do `services.json` (R13): uma linha com
    a hora; lido e apagado ao abrir, vale 10 minutos. Fora do backup.
  - Arquivo `update-seen` no mesmo lugar (R10): a versão disponível numa
    linha e, na outra, quando este Papeo a viu pela primeira vez
    (`first_seen`, `seen_in`). Outra versão, lixo ou hora no futuro
    recomeçam a espera; sem versão disponível, o arquivo é apagado (versão
    retirada e publicada de novo espera outra vez). Fora do backup e da
    sincronização.
  - `updateHold.ts` manda os avisos um de cada vez, na ordem (o comando é
    assíncrono), junta as mudanças do mesmo instante e manda de novo o que
    falhou.
  - **Segurança:** o caminho novo não afrouxa a conferência da assinatura;
    o que muda é não haver clique, e por isso a espera de 24 horas (R10).
    O sinal de "algo por enviar" só atrasa a instalação: uma webview da
    interface ou um site que mentisse nele não instala nada (o aviso e o
    botão de atualizar continuam). A espera de 24 horas não depende de
    nada que venha do `latest.json`: quem o alterasse não a pularia.
  - **Plataformas:** no Windows o instalador (NSIS, modo passivo) mostra a
    barra de progresso e reabre o app com os mesmos argumentos; no macOS o
    app é trocado no lugar e reiniciado.

`updater.rs` (só pelo Rust, sem permissões `updater:*` para JS, TLS do
sistema), `WhatsNew.svelte`, `notes.ts`, `release.yml`
(`check-updater-json`).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R2–R4 | atualizações reais 0.4.1 → 0.13 | ok | não verificado |
| R5 | `notes.test.mjs` | ok | — |
| R6 | teste de `updates` no núcleo | — | — |
| R8, R9 | testes `auto_install_needs_an_explicit_yes`, `the_choice_never_turns_auto_on_by_itself`, `updates_wait_for_notice` (núcleo); mock no navegador (aviso com três escolhas, pergunta única, Configurações) | não verificado no app | não verificado no app |
| R11, editor sem foco | `tests/notification-shim.test.mjs` verifica perda de foco, limpeza e remoção | teste JS | teste JS |
| R10–R12, R14 | `remembers_when_a_version_was_first_seen` (app); testes de `papeo_core::update` (`installs_only_when_everything_is_quiet`, `waits_a_day_after_seeing_the_release`, `needs_an_idle_computer_or_a_dark_screen`, `a_failure_waits_before_trying_again`); `tests/update-hold.test.mjs`; `tests/notification-shim.test.mjs` (texto no campo em foco de um site). Sem teste: a leitura dos fatos (`updater::facts`), a queda de rede e a tela cheia no Windows | não verificado (atualização real) | não verificado (atualização real) |
| R13 | teste `hidden_mark_is_only_good_for_a_while` | não verificado | não verificado |
| R15 | leitura do código (`auto_install_now` usa o mesmo `Update` do plugin) | não verificado | não verificado |
| R16 | mock no navegador (`?demo&auto`) | não verificado no app | não verificado no app |
