# 49 — Espaço do e-mail sem rede

- **Estado:** implementada (aprovada pelo Ygor em 2026-12-03; R10 alterado na revisão e aprovado pelo Ygor em 2026-12-03; conferência no app nativo pendente)
- **Versão:** 0.24.0
- **Relacionadas:** 42 (ler e-mail sem rede; substitui R3, R4 e R5 dela),
  09 (e-mail), 11 (persistência), 05 (bloqueio e privacidade)

## Problema

A spec 42 guarda no máximo 200 mensagens e 200 MB por conta, adianta só as
20 mais novas da Caixa de Entrada e apaga o que ficou 60 dias sem leitura.
Quem viaja ou trabalha muito sem rede quer reservar mais espaço (1 GB, por
exemplo) e ter a caixa inteira disponível até esse limite; quem tem pouco
disco quer menos. Hoje ninguém escolhe: o limite é fixo, por conta, e a
idade apaga mensagens mesmo com espaço sobrando.

## Fora do escopo

- Adiantar outras pastas além da Caixa de Entrada (Enviados, arquivo,
  pastas da pessoa); o que a pessoa abre em qualquer pasta continua sendo
  guardado (spec 42, R1).
- Cota "sem limite".
- Mudar os limites por item: 2 MB por mensagem, 10 MB por anexo e 2 MB por
  anexo no adiantamento continuam (spec 42, R4 e R24).
- Escolher a ordem de saída ou fixar mensagens para nunca saírem.
- Mensagens guardadas no backup ou na sincronização (continua fora; spec
  42, R21).

## Requisitos

### Cota

- **R1.** Onde "Ler e-mail sem rede" estiver ligado, o Papeo deve oferecer
  em Preferências > E-mail o modo do espaço: "Total para todas as contas"
  ou "Por conta". O padrão é "Por conta".
- **R2.** No modo total, a pessoa deve escolher uma cota da lista 100 MB,
  200 MB, 500 MB, 1 GB, 2 GB, 5 GB e 10 GB, que vale para a soma de todas
  as contas com leitor. Ao trocar para o modo total, a cota começa na menor
  da lista em que caiba a soma das cotas por conta (no máximo 10 GB).
  (alterado na implementação: a cada troca, não só na primeira; o arquivo
  não distingue a primeira vez.)
- **R3.** No modo por conta, a pessoa deve escolher a cota de cada conta com
  leitor, da mesma lista; conta sem escolha usa 200 MB (o limite da spec
  42).
- **R4.** A cota conta mensagens e anexos juntos, pelo tamanho no disco
  (cifrado). Além da cota, o Papeo deve guardar no máximo 10.000 mensagens
  por conta; esse teto interno não é escolhido pela pessoa.

### Ordem de saída

- **R5.** Quando guardar uma mensagem ou anexo passar da cota (da conta ou
  total, conforme o modo), o Papeo deve tirar mensagens inteiras (com os
  anexos) nesta ordem até caber: primeiro as que foram adiantadas e nunca
  abertas, da mais antiga (data da mensagem) para a mais nova; depois as
  abertas, da lida há mais tempo para a lida mais recentemente. A mensagem
  que acabou de ser aberta nunca sai por causa dela mesma.
- **R6.** No modo total, a ordem de R5 vale entre todas as contas juntas.
- **R7.** Quando a pessoa diminuir uma cota ou trocar de modo e o guardado
  passar da nova cota, o Papeo deve mostrar quanto será apagado (mensagens e
  MB, por conta) e pedir confirmação; confirmado, apagar o excedente na
  ordem de R5; cancelado, manter a cota anterior. Aumentar a cota não apaga
  nada.

### Adiantamento (substitui spec 42, R3)

- **R8.** Onde a opção estiver ligada, enquanto o leitor de uma conta
  estiver à vista, o app desbloqueado e a conexão livre, o Papeo deve
  adiantar as mensagens da Caixa de Entrada ainda não guardadas, da mais
  nova para a mais antiga, uma por vez, sem marcá-las como lidas (`peek`),
  até a primeira destas: a cota encher, o teto de R4, o fim da pasta.
- **R9.** O adiantamento deve parar quando a pessoa agir no leitor, a
  conexão cair, o app bloquear ou o leitor sair de vista, e retomar na
  próxima vez pulando as já guardadas.
- **R10.** (alterado na revisão; aprovado pelo Ygor em 2026-12-03) O
  adiantamento só pode tirar, para abrir espaço, mensagens adiantadas e
  nunca abertas mais antigas (pela data) que a que vai guardar, na ordem de
  R5 e só da mesma conta; nunca uma aberta pela pessoa. Se nem assim a
  próxima couber, ele para ali, sem baixá-la. Assim, com a cota cheia, as
  mensagens novas da Caixa de Entrada continuam chegando no lugar das
  adiantadas antigas que ninguém abriu.
- **R11.** Se o disco onde ficam os dados do Papeo tiver menos de 1 GB
  livre, então o adiantamento não deve começar ou deve parar, e a abertura
  de mensagens segue sem guardar (spec 42, R6).

### Retenção (substitui spec 42, R5)

- **R12.** O Papeo não deve apagar mensagens guardadas por idade. Elas saem
  só pela cota (R5, R7), pelo servidor (spec 42, R11 e R12) e pelas
  limpezas da spec 42 (R17 a R19).

### Tela e preferências

- **R13.** Em Preferências > E-mail, o Papeo deve mostrar o uso diante da
  cota: no modo total, uma barra com a soma e o uso de cada conta; no modo
  por conta, uma barra por conta. Ao atingir o teto de R4, a conta mostra
  "Limite de 10.000 mensagens atingido".
- **R14.** Se a cota escolhida for maior que o espaço livre do disco somado
  ao que já está guardado, então o Papeo deve avisar "Não há espaço livre
  no disco para toda a cota" ao lado da escolha, sem impedir a escolha.
- **R15.** O modo e as cotas devem ir no backup e na sincronização, junto
  das preferências; a cota de uma conta que não existe no aparelho é
  ignorada, e a de uma conta removida sai da preferência.
- **R16.** Os textos novos devem existir em português e em inglês.

## Perguntas

Decididas pelo Ygor em 2026-12-03: cota escolhida pela pessoa, com as duas
formas (total ou por conta); adiantar até encher; sem apagar por idade
enquanto houver espaço na cota. As recomendações abaixo foram aprovadas
com a spec ("Aprovado, pode implementar", 2026-12-03).

- [x] Lista de tamanhos (100 MB a 10 GB). **Recomendação:** essa lista;
  valores fixos evitam número inválido.
- [x] Padrão "Por conta" com 200 MB (o comportamento de hoje). **Recomendação:**
  sim; quem atualiza não perde nem ganha nada sem escolher.
- [x] Teto interno de 10.000 mensagens por conta (o índice cifrado é lido
  inteiro a cada operação). **Recomendação:** 10.000; medir o tempo do
  índice antes de subir.
- [x] No modo total, a primeira conta aberta pode ocupar a cota inteira com
  o adiantamento. **Recomendação:** aceitar; a pessoa que quer dividir usa o
  modo por conta.
- [x] Só a Caixa de Entrada no adiantamento. **Recomendação:** sim nesta
  spec; Enviados pode vir depois.
- [x] Mostrar o adiantamento em andamento no leitor (ex.: "Guardando para
  ler sem rede… 340 de ~1.200")? **Recomendação:** não; só o uso em
  Preferências (R13).

## Design

- **Módulos:**
  - `crates/papeo-core/src/mail_offline.rs`: limites deixam de ser
    constantes fixas (`MAX_BYTES`, `MAX_MESSAGES`, `PREFETCH`, `MAX_AGE`
    saem; entram `MAX_ENTRIES = 10_000`, `QUOTA_CHOICES_MB`,
    `DEFAULT_QUOTA_MB = 200`). `Entry` ganha `opened: bool` e `date: i64`
    (data da mensagem, segundos Unix), ambos `serde(default)`. `evict`
    recebe o limite em bytes e devolve as que saem na ordem de R5;
    `eviction_order` puro, usado também no modo total sobre as entradas de
    todas as contas (R6) e na prévia de R7. `expired` sai (R12). Regra
    pura `prefetch_fits(free, size)` (R10).
  - `crates/papeo-core/src/settings.rs`: `mail_offline_quota:
    OfflineQuota { mode: Total | PerAccount, total_mb: u32, accounts:
    BTreeMap<String, u32> }`, `serde(default)`; valor fora da lista cai no
    mais próximo abaixo dela.
  - `src-tauri/src/mail_offline.rs`: `put`, `put_attachment` e o novo `trim`
    leem a cota em vigor; no modo total, carregam os índices de todas as
    contas sob o mesmo lock do armazenamento, escolhem o que sai pela regra
    pura e regravam só os índices mudados. `prune` sai. `usage` devolve
    também cota, teto atingido e espaço livre do disco (R13, R14). Espaço
    livre por `sysinfo::Disks` (ligar a feature `disk` do `sysinfo` já
    usado), procurando o disco que contém `app_local_data_dir`.
  - `src-tauri/src/mailbox.rs`: `prefetch_run` passa a percorrer a Caixa de
    Entrada por páginas (`list_from` com deslocamento) até R8–R11; a
    mensagem adiantada é gravada com `opened = false` e sem `read_at`
    (hoje grava `read_at = now`, o que a colocaria entre as lidas
    recentes); abrir uma adiantada marca `opened = true`. `folders` deixa
    de chamar `prune`.
  - `src-tauri/src/commands.rs`: `set_preferences` aceita
    `mailOfflineQuota`; ao diminuir, roda `trim` em `spawn_blocking`. Prévia
    de R7: comando novo `mail_offline_trim_preview(quota)`, que devolve por
    conta o que sairia, sem apagar.
  - `src/lib/Preferences` (E-mail): modo, cotas, barras, avisos e a
    confirmação de R7; `src/lib/api.ts`, `src/lib/devMock.ts` e textos
    pt/en.
- **Dados persistidos:** `Settings.mail_offline_quota` novo, com leitura de
  arquivo antigo (ausente → por conta, 200 MB; teste); vai no backup e na
  sincronização. Índice `mail-offline/<id>/index.bin` ganha `opened` e
  `date` por entrada, com `serde(default)`: índice antigo lê `opened =
  true` (eram todas lidas ou adiantadas como lidas) e `date = saved_at`;
  `VERSION` continua 1. Atualizar `sdd/arquitetura.md` (§5.2 preferências,
  §6 comandos e §10 e-mail sem rede) no mesmo commit, e riscar na spec 42
  R3, R4 (limites de conta) e R5 com "substituído pela spec 49".
- **Comandos e permissões:** `mail_offline_trim_preview` novo em `COMMANDS`
  (`src-tauri/build.rs`), capability `default` (nunca `services`),
  `ensure_unlocked`; `mail_offline_usage` com campos novos; teste de
  capabilities atualizado.
- **Concorrência:** o modo total pega o lock único do armazenamento uma vez
  e lê vários índices; nunca o `AppState::lock()` antes dele (pode pegá-lo
  por um instante dentro, como hoje). O adiantamento continua cedendo a
  qualquer comando do leitor (contador de atividade) e usando só a conexão
  livre; páginas da lista são pedidos curtos entre ações. `trim` roda em
  `spawn_blocking` e confere a opção ligada sob o lock, como `put`.
- **Segurança e privacidade:** mais e-mail no disco quando a pessoa escolhe
  cota maior; mesma cifra, chave e limpezas da spec 42. O teto de 10 GB e o
  aviso de disco (R14) evitam encher o disco sem querer. Nenhum assunto,
  remetente ou corpo no log.
- **Plataformas:** iguais; o espaço livre vem do `sysinfo` nos dois.
- **Notas da implementação (2026-12-03):**
  - `mail_prefetch(id, skip)` faz uma página (até 50) e devolve
    `{saved, next}`; a tela (`MailReader.prefetchInbox`) pede o passo
    seguinte enquanto o leitor está montado e a janela visível. Sair de
    vista para o laço na volta seguinte, ou seja, no fim da página em
    curso (até 50 mensagens); ação da pessoa e bloqueio param na hora,
    como antes (`interrupted`).
  - Nova mensagem chegando durante o adiantamento desloca as páginas por
    número de sequência: no pior caso, uma mensagem fica para a próxima
    rodada (as já guardadas são puladas pelo UID).
  - No modo total, o guardado das outras contas (`stored_elsewhere`) é
    lido uma vez por página; abrir mensagem em outra conta durante a
    página pode passar da cota por pouco até a próxima abertura, que tira
    o excedente.
  - Cifra acrescenta poucos bytes: o adiantamento conta 64 bytes de folga
    por arquivo ao conferir se cabe.
  - Espaço livre: `sysinfo::Disks` (feature `disk`), o disco de ponto de
    montagem mais longo que contém a pasta, em cache por 30 s. Sem saber o
    espaço, guarda.
- **Revisão independente (2026-12-03):** 8 achados, nenhum alto.
  - Corrigidos: erro ao guardar (cofre, disco, opção) faz o adiantamento
    parar (`Stored::Failed`) em vez de baixar a caixa inteira à toa; antes
    de baixar cada mensagem, `prefetch_room` confere se ela cabe (pelo
    tamanho no servidor até 2 MB), para não baixar e descartar a cada
    leva; no modo total, abrir não tira nada da própria conta antes de
    `trim` escolher entre todas (R6); cancelar a confirmação volta os
    seletores à cota em vigor; a confirmação mostra o que sai por conta.
  - Lacuna de desenho: com a cota cheia, o R10 original nunca deixava
    entrar mensagem nova. R10 alterado (acima) para trocar adiantadas
    antigas nunca abertas pelas novas; aprovado pelo Ygor em 2026-12-03.
  - Aceitos: entre a prévia (R7) e "Apagar e mudar", uma abertura ou
    adiantamento pode fazer `trim` tirar um pouco mais que o mostrado; um
    adiantamento que leu a cota antiga pode passar da nova por uma
    mensagem até a próxima abertura; cota menor que chega pela
    sincronização ou pelo backup não pede confirmação e vale a partir da
    próxima gravação.
  - R2 "pela primeira vez": ajustado na spec (a cada troca).
  - Reconferência das correções: a data da conferência de espaço e a da
    gravação passaram a ser a mesma (sem `Date`, a da lista); o espaço do
    adiantamento conta o déficit quando o uso já passa da cota; na tela,
    trocar com confirmação pendente não volta o seletor, prévia que falha
    ou chega fora de ordem não vale, e depois de salvar os seletores
    mostram a cota em vigor. A estimativa por `min(tamanho no servidor,
    2 MB)` é conservadora: com menos de 2 MB livres, uma mensagem grande
    só por anexo pode parar o passo.

## Tarefas

1. [x] Núcleo: `Entry.opened/date`, `eviction_order`, `evict` com limite,
   teto de 10.000, sem `expired` (R4–R6, R10, R12) — testes
   `prefetched_unopened_leave_first`, `total_mode_evicts_across_accounts`,
   `old_index_reads_as_opened`, `prefetch_stops_without_evicting`.
2. [x] Preferência `OfflineQuota` com leitura de arquivo antigo e valor fora
   da lista (R1–R3, R15) — testes em `settings.rs`.
3. [x] Armazenamento: cota em vigor, modo total, `trim`, prévia, uso com
   cota e disco (R5–R7, R11, R13, R14) — testes com pasta temporária.
4. [x] Adiantamento por páginas até a cota (R8–R11) — teste da regra pura;
   laço em `papeo_core::prefetch` testado com o servidor IMAP falso
   (2026-12-04).
5. [x] Preferências: modo, cotas, barras, avisos, confirmação; `api.ts`,
   `devMock.ts`, textos pt/en (R7, R13, R14, R16) — `pnpm check`,
   `pnpm test`, demonstração `?demo`.
6. [x] `arquitetura.md`, spec 42 riscada, índice das specs.

## Verificação

Windows: testes executados em 2026-12-03 (`cargo test -p papeo-core`,
`cargo test -p papeo --lib`, `pnpm test`, `pnpm check`). macOS: só
`cargo clippy -p papeo-core --target aarch64-apple-darwin`; o crate do app
não compila para macOS no Windows (falta `cc` para `objc2`). Navegador:
conferido em 2026-12-03 no `?demo` (navegador do T3, interface em
inglês), 1280 px e 390 px, claro e escuro, foco por teclado: ligar a
opção, adiantamento por páginas (64 mensagens, mais de uma página), cota
por conta, confirmação com a lista por conta, "Cancelar" volta a cota em
vigor, "Apagar e mudar" aplica, modo total com barra e cota inicial, aviso
de disco (o demo informa 1,5 GB livres), sem transbordar a 390 px com a
barra lateral recolhida. Corrigidos na conferência: a cota enviada era um
proxy reativo (o `devMock` recusava a cópia; agora `$state.snapshot`), a
chave da opção descia para o meio do bloco, o aviso de disco não ficava
vermelho e o uso por conta era cortado no estreito. A barra lateral aberta
a 390 px ocupa a tela (pendência antiga, fora desta spec).

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `pnpm check`; navegador (`?demo`) | não verificado | ok (navegador) |
| R2 | `quota_snaps_to_choices` (`total_for`); navegador: cota inicial do total | não verificado | ok (núcleo e navegador) |
| R3 | `quota_snaps_to_choices`, `total_quota_trims_across_accounts` | não verificado | ok |
| R4 | `entry_cap_applies_per_account`, `evicts_oldest_read_first` | não verificado | ok |
| R5 | `prefetched_unopened_leave_first`, `evicts_oldest_read_first` | não verificado | ok |
| R6 | `total_mode_evicts_across_accounts`, `total_quota_trims_across_accounts` | não verificado | ok |
| R7 | `total_quota_trims_across_accounts` (prévia sem apagar, aplicar apaga); navegador: confirmação, cancelar e aplicar | não verificado | ok (armazenamento e navegador) |
| R8 | `prefetch_page` por página; servidor IMAP falso: `pages_until_the_end_of_the_folder`, `saves_newest_first_without_marking_seen_and_skips_stored` | não verificado | ok (núcleo); app nativo não verificado |
| R9 | laço da tela desmontado com o leitor (`{#key service.id}`); `interrupted` como na spec 42; servidor IMAP falso: `interruption_stops_before_the_next_message`, `busy_connection_does_nothing`, `dropped_connection_keeps_what_was_saved`, `recreated_folder_between_list_and_open_stops` | não verificado | ok (núcleo); app nativo não verificado |
| R10 | `prefetch_stops_without_evicting`, `prefetch_stops_at_quota_without_evicting`; servidor IMAP falso: `full_quota_stops_before_downloading` (nada baixado), `room_runs_out_mid_page`, `stop_from_the_store_ends_the_step_and_skipped_goes_on` | não verificado | ok (regras, armazenamento e laço) |
| R11 | `free_space_reads_the_disk`; parada do adiantamento sem teste | não verificado | ok (leitura do disco) |
| R12 | `expired`/`prune` removidos; nenhuma chamada restante (`rg`) | não verificado | ok |
| R13 | navegador: barras por conta e total | não verificado | ok (navegador) |
| R14 | navegador: aviso com 2 GB e 1,5 GB livres | não verificado | ok (navegador) |
| R15 | `mail_offline_quota_defaults_to_per_account`, `quota_snaps_to_choices` (`sanitized`); remoção em `remove_service` | não verificado | ok (núcleo) |
| R16 | `pnpm test` (i18n) | — | ok |
