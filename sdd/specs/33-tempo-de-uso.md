# 33 — Tempo de uso por conta

- **Estado:** implementada
- **Versão:** 0.19.0
- **Relacionadas:** 04, 05, 11, 12, 17, 30, 32

## Problema

O Tempo de Uso do macOS e o do Windows veem o Papeo como um app só. A
pessoa não sabe quanto do tempo foi para o "WhatsApp pessoal" e quanto foi
para o "Slack trabalho", nem compara duas contas do mesmo serviço.

## Fora do escopo

- Metas, limites, alertas ou bloqueio por tempo.
- Histórico além de 7 dias, gráficos por hora e horários de uso.
- Medir atenção dentro do site (leitura parada, vídeo, chamada sem mexer no
  computador): o corte é a inatividade do sistema.
- Contar a outra metade da tela dividida só porque está à vista: conta a
  metade em foco.
- Sincronizar entre computadores ou levar no backup.
- Precisão abaixo de 15 s: cada troca de conta pode errar até uma volta da
  manutenção.

## Requisitos

- **R1.** O Papeo deve oferecer a opção "Tempo de uso" em Configurações →
  Privacidade, desligada por padrão. Arquivo de configuração antigo lê
  desligada.
- **R2.** Onde a opção estiver ligada, a cada volta da manutenção (15 s) o
  Papeo deve somar 15 s à conta em uso: a da janela separada em foco; senão,
  com a janela principal em foco, visível, não minimizada e sem tela por
  cima, a conta ativa (na tela dividida, a metade em foco). Conta aberta no
  leitor nativo (e-mail, Talk) conta mesmo com o site hibernado.
- **R3.** O Papeo não deve somar tempo enquanto o app estiver bloqueado, a
  tela do computador estiver apagada, o sistema estiver sem uso há 2 min ou
  mais, na volta em que detectar que o computador dormiu, nem com o Início,
  as Tarefas, as Configurações ou outro app em primeiro plano.
- **R4.** Quando a inatividade do sistema chegar a 2 min com uma conta em
  uso, o Papeo deve descontar dela o que somou nesses 2 min (sem passar de
  zero), mesmo que a tela tenha apagado ou o app bloqueado antes disso.
- **R5.** O Papeo deve somar por dia na data local e guardar só hoje e os 6
  dias anteriores; dias mais antigos saem na gravação seguinte, mesmo com a opção desligada.
- **R6.** Onde a opção estiver ligada e o app desbloqueado, o Início deve
  mostrar o cartão "Tempo de uso" com as contas do maior para o menor tempo,
  alternando "Hoje" e "7 dias". Sem nenhum tempo hoje nem nos 7 dias, o
  cartão não aparece; com tempo só num dos períodos, o outro diz que não há
  registro.
- **R7.** Configurações → Privacidade deve mostrar a mesma lista abaixo da
  opção e o botão "Apagar histórico", que zera tudo, inclusive o que ainda
  não foi gravado.
- **R8.** Enquanto uma conta estiver fora do modo atual, o Papeo deve
  escondê-la das duas listas (como as recentes), sem parar de medi-la.
- **R9.** Quando a pessoa desligar a opção, o Papeo deve parar de contar e
  tirar o cartão do Início; o histórico fica até "Apagar histórico" ou até
  vencer os 7 dias.
- **R10.** Quando uma conta for removida, tiver os dados apagados ou não
  voltar no backup restaurado, o Papeo deve apagar o tempo dela; "Esqueci o PIN"
  apaga tudo.
- **R11.** O Papeo deve guardar só data, id da conta e segundos, num
  arquivo deste computador, fora do backup e da sincronização. A opção
  também é deste computador: restaurar um backup não a liga nem desliga.
- **R12.** Se o arquivo estiver ilegível, grande demais ou for de versão mais
  nova, então o Papeo deve começar do zero, sem afetar o resto do app.
- **R13.** Enquanto o app estiver bloqueado, o Papeo deve recusar a leitura
  do tempo de uso; webviews de sites (`svc-*`) nunca leem nem apagam.

## Perguntas

- [x] Onde mostrar: no Início e em Configurações → Privacidade (usuário,
  2026-11-28).
- [x] Retenção: 7 dias para começar (usuário, 2026-11-28).
- [x] Padrão: desligada (usuário, 2026-11-28).
- [x] Restaurar backup mantém a opção deste computador (conselho,
  2026-11-28; como `updates` e `lock`, e o histórico já é local).
- [x] Contas fora do modo: escondidas na exibição, medidas sempre (conselho,
  2026-11-28; segue o padrão das recentes).

## Design

- **Módulos:**
  - `papeo_core::usage` (novo, sem Tauri): `UsageLog { version, days:
    BTreeMap<dia, BTreeMap<id, u32>> }` com `add`, `take_back` (R4),
    `prune`, `totals(hoje, dias)`, `forget`, `clear`; leitura tolerante
    (R12). Função pura `usage_tick` (com `UsageProbe`) com a regra de R2–R3, testada
    no estilo de `lock::auto_lock_due`.
  - `src-tauri/src/usage.rs` (novo): `UsageStore` no molde de
    `address_book.rs` (lock próprio, `saving`, contador de `forget` para
    uma gravação atrasada não ressuscitar dado apagado), `tick`, `flush`,
    `forget`, `forget_all`.
  - `lib.rs::spawn_maintenance`: chama `usage::tick` reaproveitando
    `visible`, `slept`, `idle::system_idle()` e `idle::display_asleep()`
    já lidos na volta; grava a cada 20 voltas (5 min) se mudou, e na saída
    (`RunEvent::Exit`).
  - Limpeza: `mail::forget`/`remove_service`, `clear_service_data`,
    `import_config` (só as contas que não voltam) e `lock::wipe_integrations`.
  - Interface: `UsageList.svelte` (cartão no `Home.svelte` e lista em
    `Settings.svelte`, Privacidade); textos em `pt` e `en`.
- **Dados persistidos:** `usage.json` em `app_local_data_dir`, modo
  `0600`, gravação atômica (`papeo_core::write_atomic`), leitura limitada a
  256 KB + 1 byte; poda ao gravar. `Settings.usage_tracking` (`bool`, padrão `false`;
  `#[serde(default)]`). Fora do `services.json`, do backup e do `sync`.
- **Comandos e permissões:** `get_usage` (recusa bloqueado; filtra pelo
  modo; devolve hoje e 7 dias por id) e `clear_usage` em `COMMANDS`
  (`build.rs`) e na capability `default`; `api.ts`, `devMock.ts`.
  `set_preferences` ganha `usageTracking`. Nada no `Snapshot` além da
  opção: a lista é buscada ao abrir o Início ou a seção.
- **Concorrência:** `tick` lê `active`, `detached_focus`, `window_focused`,
  `overlay` e `locked` num escopo curto de `AppState::lock()`, solta e só
  então pega o lock do `UsageStore`; os dois nunca juntos. Disco fora dos
  dois. Nada de `is_focused`/`is_visible` com lock (o `visible` da volta já
  é lido fora).
- **Segurança e privacidade:** nenhum script novo nos sites, nenhum IPC
  novo para `svc-*`, nada na rede. O arquivo revela hábitos: só id e
  segundos, permissão do dono, apagável, recusado com o app bloqueado.
- **Plataformas:** iguais; onde o sistema não informar inatividade
  (`system_idle()` = `None`), não conta (R3 mais conservador).

## Tarefas

1. [x] `papeo_core::usage` e `Settings.usage_tracking` (R1, R4, R5, R11,
   R12) — testes de soma, desconto, poda, `forget`/`clear`, arquivo
   antigo, ilegível e de versão nova.
2. [x] Regra `usage_tick` (R2, R3) — testes por combinação (foco,
   janela separada, divisão, bloqueio, tela por cima, inatividade, repouso,
   tela apagada, sem conta).
3. [x] `usage.rs`, laço e saída (R2–R5); limpezas (R10) — testes de
   `forget` entre a leitura e a soma, poda ao gravar, `forget_all` com a
   sobra do temporário e arquivo grande.
4. [x] Comandos, ACL, `api.ts`, `devMock.ts` (R8, R13) — teste de
   capability.
5. [x] Cartão no Início e seção nas Configurações (R6, R7, R9) — mock e
   matriz visual.
6. [x] `arquitetura.md` (§6 arquivo, §7 comandos) e `docs/CONTEXTO.md`.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1–R13 | não verificado | — | — |
