# 05 — Bloqueio e privacidade

- **Estado:** entregue (0.1, 0.12), retroativa
- **Relacionadas:** 02, 03, 06

## Problema

As conversas ficam à vista de quem passa pelo computador, e os sites dentro
do app poderiam agir em nome de outros.

## Requisitos

- **R1.** Onde o bloqueio estiver ligado, o Papeo deve abrir bloqueado,
  bloquear por tempo parado ou ao esconder a janela e pedir Touch ID, senha
  do sistema ou Windows Hello para desbloquear.
- **R2.** Se o sistema não tiver autenticação, então o Papeo deve oferecer
  um PIN próprio (4–64 caracteres, Argon2id, espera crescente depois de 5
  erros, até 15 min).
- **R3.** Enquanto bloqueado, o Papeo deve esconder todas as webviews,
  tornar a interface `inert` e recusar ações que mostrem conteúdo
  (responder, abrir anexo, prévia de link).
- **R4.** Ligar o bloqueio deve exigir autenticação.
- **R5.** O PIN nunca deve ir para o backup nem para a sincronização.
- **R6.** O Papeo deve permitir esconder a janela de capturas e
  compartilhamentos de tela.
- **R7.** Os sites só devem poder chamar `service_notify` e
  `service_status`; a conta é identificada pelo rótulo da webview.
- **R8.** Notificação, "desconectado", microfone/câmera e resposta rápida só
  devem valer quando a página aberta for do próprio site (`same_site`).
- **R9.** Onde a conta for um site `http`, o Papeo deve avisar na barra do
  topo.
- **R10.** "Sair da conta e apagar dados" deve apagar a sessão da conta,
  com confirmação.
- **R11.** "Esqueci o PIN" deve, antes de desbloquear, encerrar o e-mail por IMAP e o Talk de todas as contas (vigias, conexões, tokens, login da Microsoft aberto), cancelar os envios na espera e apagar senhas (com cópias `.corrompido`; no Windows, toda credencial genérica `Papeo/mail/svc-<id>[#n]` do cofre, também de contas que já saíram da configuração, aceitando só sucesso ou "não existe"), endereços, listas guardadas, fila de envio e anexos temporários. Se a limpeza local falhar (inclusive um temporário preso), então o app deve continuar bloqueado com o PIN, e o IMAP/Talk e as tarefas voltam como estavam. Se falhar a última gravação de `services.json`, a configuração restaurada deve conservar o PIN, as sessões e as integrações IMAP/Talk também depois de reabrir o aplicativo. Depois da desconexão local do Drive, os temporários são conferidos antes do cofre e das filas; as demais etapas são irreversíveis (cofre, fila, endereços, listas) e idempotentes: repetir — também depois de fechar o app no meio, que reabre bloqueado com o PIN — continua de onde parou. As gravações saem fora do lock do estado e do executor. A revogação remota do Talk é melhor esforço e nunca segura a limpeza.
- **R12.** O tempo para o bloqueio automático não deve correr enquanto uma janela separada do Papeo estiver em foco, em qualquer ordem dos eventos de foco do sistema (a principal perdendo o foco para a separada não começa a contar); "bloquear ao esconder" conta qualquer janela do Papeo à vista, também ao fechar a principal para a bandeja. Ativar uma conta separada bloqueado não mostra a janela dela.
- **R13.** Bloqueado, o Papeo não deve: restaurar backup (conferido de novo no mesmo lock em que tarefas e contas trocam), distribuir as prévias das salas do Talk (eventos só para as telas do leitor e só desbloqueado) nem concluir tarefa pelo botão do lembrete ("Adiar" continua, sem mostrar nada).
- **R14.** Fechar um modal deve devolver o foco à conta aberta só quando ela mostra o site; no leitor, o foco fica na interface. ⌘R recarrega a conta em foco (janela separada, se é ela) e nunca o site escondido de uma conta no leitor.
- **R15.** Login do Talk, do Google Drive ou da Microsoft (Outlook) que termine com o app bloqueado, depois de um "Esqueci o PIN" começado durante a espera, ou com a conta removida não grava nada (conferido sob o lock junto com a gravação, e de novo depois de gravar a senha, que é apagada se algo mudou) e revoga a credencial recém-criada quando o serviço permite. "Mostrar na pasta" de anexo é recusado bloqueado; abrir uma janela separada bloqueado nunca a traz para a frente.
- **R16.** O que estava em voo durante a recuperação ou a remoção da conta não volta: envio que conferiu a conta antes e entra na espera depois confere de novo e é recusado; endereços lidos e a leitura dos enviados antigos são descartados; foto, miniatura e arquivo do Talk baixados depois não entram na memória, não abrem nem vão para Downloads (também se o app bloqueou).

## Design

`lock.rs` (`LAPolicy::DeviceOwnerAuthentication`,
`IUserConsentVerifierInterop`, PIN com `papeo_core::pin`),
`apply_layout` (esconde com `locked`), `LockScreen.svelte`,
capabilities (§7.1 da arquitetura), `privacy::same_site`.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | uso real (Touch ID) | ok | não verificado |
| R2, R5 | testes de `pin.rs` e `store.rs` | — | não verificado (sem Hello) |
| R3 | mock (tela de bloqueio, foco) | parcial | — |
| R7 | `capabilities.test.mjs` | ok | ok |
| R8 | testes de `privacy.rs` | — | — |
| R11 | `lock::forget_pin_locked`, `wipe_integrations`, `restore_integrations`; testes `secrets::tests` | não verificado (perfil real não usado) | não verificado |
| R12–R14 | leitura do código; clippy; testes `lock::tests` (`hiding_main_with_a_detached_window_does_not_lock`, `focus_moving_to_the_detached_window_does_not_start_the_clock`) | parcial (decisão testada; eventos nativos não medidos) | não verificado |
| R11 (fila inteira, falha, em voo) | autoteste `recovery_case` (dados sintéticos na pasta temporária: falha ao apagar mantém bloqueado com PIN e IMAP; recuperação apaga fila com órfão/ilegível/pela metade, cofre, endereços, listas; nada regravado 7 s depois); testes do `outbox` | ok (autoteste) | não verificado (cofre do sistema fora do autoteste) |
| R15 | `talk::wait_login`, `sync::sync_connect`, `commands::mail_microsoft_login`, `lock::wipes`, `mail_reveal_file`, `detach::focus`; clippy | não verificado (login real) | não verificado |
| R11 (temporário, cofre do Windows) | testes `attachment::tests` (pasta apagada; ausente não é erro; preso é erro), `secrets::tests::only_papeo_credentials_are_owned`; clippy cruzado Windows | ok (testes) | não verificado (cofre real não usado) |
| R16 | testes `outbox::tests::forget_between_check_and_enqueue_is_not_undone`, `address_book::tests` (2); `talk::still_valid`; clippy | ok (testes) | — |
| R11 (falha na última gravação) | `lock::tests::failed_final_write_restores_accounts_on_disk` força erro de escrita, libera o arquivo e compara a configuração regravada e em memória com a original, inclusive PIN, sessões, IMAP e Talk | ok | compilado com Clippy cruzado |
