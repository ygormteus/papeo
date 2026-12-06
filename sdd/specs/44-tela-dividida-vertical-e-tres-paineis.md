# 44 — Tela dividida em cima/embaixo e com três painéis

- **Estado:** implementada (conferência no app nativo pendente)
- **Versão:** 0.23.0
- **Relacionadas:** 30 (tela dividida), 32 (janela separada), 12
  (memória, hibernação), 33 (tempo de uso), 05 (bloqueio), 02 (não lidas)

## Problema

A tela dividida da spec 30 só põe duas contas lado a lado. Quem acompanha
três frentes (WhatsApp, e-mail e Slack) ou prefere ver duas conversas uma
sobre a outra (monitor largo e baixo, ou uma conta que pede muita largura,
como planilha de e-mail) ainda alterna na barra lateral ou abre janela
separada. A spec 30 deixou de fora "três ou mais painéis" e "divisão em
cima e embaixo".

## Fora do escopo

- Quatro ou mais painéis, e grades 2×2.
- Leiaute "um grande e dois pequenos" (em L). Ver Perguntas.
- A mesma conta em dois painéis (o WhatsApp Web só aceita uma sessão).
- Guardar quais contas estão na divisão entre aberturas do app (só o
  leiaute e as proporções ficam guardados, como hoje só a proporção).
- Arrastar um painel para fora da janela (a conta em janela separada segue
  a spec 32; ela não entra na divisão).
- Mudar a contagem do Tempo de Uso (spec 33): continua contando só o painel
  em foco.

## Requisitos

### Leiaute e escolha

- **R1.** O Papeo deve permitir dividir a tela em 2 ou 3 painéis, em uma
  destas orientações: **lado a lado** (colunas) ou **um sobre o outro**
  (linhas). Com 3 painéis, só colunas ou só linhas (sem leiaute misto).
- **R2.** Quando a pessoa dividir a tela (botão "Dividir a tela", menu da
  conta ou arrastar da barra lateral), o Papeo deve oferecer a orientação:
  "Lado a lado" e "Um sobre o outro" (arrastando: as áreas "Abrir à
  esquerda", "à direita", "em cima", "embaixo"). Sem escolha explícita,
  vale a última orientação usada neste computador; na primeira vez, lado a
  lado.
- **R3.** Quando a tela já estiver dividida em 2, o Papeo deve permitir
  acrescentar um terceiro painel pelos mesmos três caminhos de R2, na
  orientação atual; soltar numa área da orientação oposta, com 3 painéis
  já abertos, deve trocar a conta do painel sob o cursor, sem mudar o
  leiaute.
- **R4.** Quando a tela estiver dividida em 2, o Papeo deve permitir
  trocar a orientação ("Trocar para um sobre o outro" / "Trocar para lado
  a lado") sem recarregar as contas.
- **R5.** O Papeo não deve aceitar um quarto painel nem uma conta repetida
  nem uma conta em janela separada: "Dividir a tela" deve oferecer só
  contas livres, e o arraste de uma conta que já está na divisão só a
  move para outra posição.

### Proporções

- **R6.** O Papeo deve mostrar um divisor arrastável entre cada par de
  painéis vizinhos (1 divisor com 2 painéis, 2 com 3), com proporções
  independentes; cada painel deve ocupar no mínimo 20% da área e 320 px de
  largura (colunas) ou 240 px de altura (linhas).
- **R7.** O Papeo deve guardar as proporções e a orientação neste
  computador (não no backup nem na sincronização): ao dividir de novo, as
  proporções da última vez valem para o mesmo número de painéis e a mesma
  orientação; para outra combinação, vale a divisão igual.
- **R8.** Duplo clique no divisor, ou Enter nele, deve restaurar a divisão
  igual dos painéis vizinhos.

### Teclado e foco

- **R9.** O divisor deve ser um controle de teclado (`role="separator"`,
  focável por Tab): setas na direção do eixo movem 2% por toque (10% com
  Shift), Home e End levam ao mínimo e ao máximo, sempre respeitando R6.
- **R10.** O Papeo deve mover o foco entre painéis com ⌘⌥ + seta
  (macOS) e Ctrl+Alt + seta (Windows), na direção do leiaute; a seta
  oposta ao eixo não faz nada. O foco acompanha o clique no painel, como
  na spec 30 (R3).
- **R11.** Quando uma das contas sair da tela (removida, hibernada, dados
  apagados ou separada em janela), o Papeo deve tirar só o painel dela e
  manter os outros (com 3 painéis, ficam 2 com as proporções
  renormalizadas); com 2 painéis, fecha a divisão e a outra conta fica
  em foco, como na spec 30 (R4).

### Janelas estreitas

- **R12.** Se a área de conteúdo for pequena demais para o leiaute
  (largura menor que 320 px por coluna mais os divisores, ou altura menor
  que 240 px por linha), então o Papeo deve mostrar só o painel em foco
  (sem fechar a divisão) e voltar a mostrar todos quando couber de novo;
  um aviso discreto na barra de cima diz "Divisão recolhida: janela
  pequena".
- **R13.** Com a janela no tamanho mínimo (960×600, `min_inner_size` em
  `src-tauri/src/lib.rs`; conteúdo de ~700×540 px com a barra lateral),
  o Papeo deve conseguir mostrar 2 painéis lado a lado e 2 um sobre o
  outro; qualquer divisão em 3 recolhe (R12) até a janela crescer.

### Memória, não lidas e tempo de uso

- **R14.** O Papeo deve tratar todo painel como "na tela" (`on_screen`):
  nenhuma conta da divisão hiberna sozinha nem é recarregada pelo limite
  de memória (spec 12, R2 e R4), e o alarme de "não responde" vale para
  todas.
- **R15.** Quando uma divisão tiver 3 painéis, o Papeo deve avisar uma vez
  por abertura que "cada painel mantém a conta ativa e usa memória" (sem
  bloquear), e mostrar a memória somada dos painéis em
  Configurações → Sistema (a tabela que já existe, spec 12, R1).
- **R16.** Onde o Tempo de Uso estiver ligado, o Papeo deve continuar
  somando só ao painel em foco (spec 33, R2), e nunca a dois ao mesmo
  tempo; trocar o foco entre painéis troca a conta contada na volta
  seguinte da manutenção.
- **R17.** O Papeo não deve avisar a conversa aberta de nenhuma conta da
  divisão enquanto a janela estiver em foco, e deve marcá-la como vista
  (`mark_seen`), como na spec 30 (R6).

### Compatibilidade

- **R18.** Sem divisão, nada muda (nenhum custo de memória ou de consulta),
  e uma divisão de 2 colunas deve ficar idêntica à da spec 30 (mesmos
  retângulos: divisor de 6 px, faixa de foco de 3 px).
- **R19.** O Papeo deve ler a proporção antiga (`papeo.splitRatio` no
  armazenamento da interface) como a divisão de 2 colunas, e uma
  proporção inválida ou ausente vale 50%.
- **R20.** Com o app bloqueado, as webviews dos painéis devem ficar
  ocultas e voltar ao desbloquear, como hoje (R6 da spec 32 para janelas;
  `apply_layout` com `overlay`).

## Perguntas

Respondidas pelo Ygor em 2026-12-02: valem as recomendações, salvo
decisão anotada no item.

- [x] **Leiaute em L ("1 grande + 2 pequenos")?** É o que muita gente
  espera com 3 painéis. **Recomendação:** fora da primeira entrega; o
  modelo de dados (`dir` + `panes` + `ratios`) já permite acrescentar
  `Layout::OneAndTwo` depois, sem mexer em arquivo.
- [x] **Orientação com 3 painéis: livre ou fixa?** **Recomendação:** livre
  (colunas ou linhas), igual ao 2 (R1).
- [x] **Atalhos de foco.** ⌘⌥ + seta / Ctrl+Alt + seta conflitam com algo no
  Windows (Ctrl+Alt+setas gira a tela em alguns drivers Intel)?
  **Recomendação:** usar Ctrl+Alt+Shift+seta no Windows se houver
  conflito no teste; manter ⌘⌥ no macOS. `App.svelte` já ignora atalhos
  com Alt no tratador de ⌘/Ctrl (linha do `e.altKey`), então não colide.
- [x] **Mínimos de R6 e R12** (20%, 320 px, 240 px). **Recomendação:**
  começar nesses; medir com WhatsApp Web, que muda de leiaute abaixo de
  ~700 px de largura.
- [x] **Persistir quais contas** estão na divisão entre aberturas?
  **Recomendação:** não (igual à spec 30; as contas são hibernadas ao
  reabrir e reabrir 3 sites ao iniciar pesa).
- [x] **Onde guardar as proporções:** `localStorage` da interface (como
  hoje) ou `Settings`? **Recomendação:** `localStorage`, nova chave
  `papeo.splitLayout`; é preferência de tela deste computador, não vai ao
  backup nem à sincronização e dispensa migração do `services.json`.
- [x] **Aviso de memória (R15)** deve bloquear a partir de algum limite?
  **Recomendação:** só avisar; quem decide é a pessoa, e o limite de
  memória do R4 da spec 12 só age fora da tela.
- [x] **Contar o tempo de uso de todos os painéis visíveis?**
  **Recomendação:** não (a spec 33 já decidiu: conta o em foco).

- [x] **Onde mostrar a memória somada (R15).** Abrir as Configurações
  volta ao Início e fecha a divisão (`openSettings` → `activate(null)`),
  então uma linha em Configurações → Sistema nunca apareceria com os
  painéis abertos. **Decisão na implementação (2026-12-02):** a soma vai
  na dica e no rótulo do botão "Fechar divisão" ("Os 3 painéis usam
  1,1 GB"), medida pelo mesmo `get_memory` a cada 10 s só enquanto há
  divisão; a tabela por conta da spec 12 continua no Início. Revisar se o
  produto preferir outro lugar.

## Design

- **Estado** (`src-tauri/src/state.rs`, só memória): `Split` (hoje
  `{ left, right, ratio }`, com `SPLIT_GAP`, `SPLIT_BAR`, `SPLIT_MIN`,
  `SPLIT_MAX`, `clamp_ratio`, `has`, `panes`) vira
  `Split { dir: SplitDir, panes: Vec<String>, ratios: Vec<f64> }` (2 ou 3
  ids; `ratios.len() == panes.len() - 1`, cada uma a fração acumulada até
  o divisor). `Split::panes(area) -> Vec<Area>` generaliza o cálculo de
  hoje: divisores de `SPLIT_GAP` px, faixa de foco `SPLIT_BAR` no alto de
  cada painel, arredondamento igual ao de hoje (R18). `SplitDir` =
  `Columns | Rows`. `Split::clamp_ratios(ratios, area)` aplica R6.
  `Inner::in_main`, `on_screen`, `leave_split` (hoje troca `active` pela
  outra metade; passa a remover um painel e só fechar quando sobra um),
  `pane_area` e `mark_seen` (que hoje lê `split.left`/`split.right`) passam
  a iterar `panes`. `Snapshot.split` muda para
  `{ dir, panes, ratios, collapsed }` (`collapsed` = R12, calculado no
  backend com `inner.area`).
- **Webviews** (`src-tauri/src/webviews.rs`): `split_open` (hoje com
  `left_side: bool`) aceita o lado (`left | right | top | bottom`) e
  coloca a conta na posição certa (o código atual de troca de lado
  vira "mover"); `split_close`; `split_ratio` passa a `split_ratios`;
  novo `split_dir`. O trecho de `activate` que troca a metade em foco
  (linhas com `split.left = new`) vira "troca o painel em foco".
  `apply_layout` (já itera `inner.pane_area(&s.id)` para cada conta e
  posiciona fora do lock) não muda de forma: só passa a receber até três
  áreas. `split_focus` (clique no site, `service_status.focus`) já
  funciona por `Split::has`.
- **Comandos** (`src-tauri/src/commands.rs`, `lib.rs`, `build.rs`
  `COMMANDS`): `split_open(id, ratio, left)` continua para a divisão
  lado a lado (compatibilidade com `api.ts` e `devMock.ts` atuais);
  novos `split_place(id, side, ratios?, pane?)`, `split_dir(dir, ratios?)`
  e `split_ratios(ratios)` (os opcionais levam as proporções guardadas da
  combinação que resulta, R7, e o painel sob o cursor de R3; a regra fica
  em `Inner::split_place`, testável sem janela);
  `split_ratio(ratio)` continua como o primeiro divisor. Capability
  `default` (interface local); **nada** na `services` (sites `svc-*`
  continuam só com `service_notify` e `service_status`). Regerar
  `src-tauri/permissions/autogenerated/*.toml` pelo fluxo do `build.rs` e
  rodar `tests/capabilities.test.mjs`. `api.ts` (`splitPlace`, `splitDir`,
  `splitRatios`, tipo `Split`) e `devMock.ts` (caso `split_ratio` e
  novos).
- **Interface** (`src/App.svelte`): hoje `splitPanes`, `SPLIT_GAP`,
  `RATIO_KEY = "papeo.splitRatio"`, `savedRatio`, `dragDivider`,
  `dropZones` (`left`, `right`, `here`), `openBeside` e `pickerItems`
  assumem duas colunas. Generaliza-se para N painéis com `dir`
  (`paneRects` espelha `Split::panes` do Rust: mesmo cálculo nos dois
  lados); `dragDivider` ganha o índice do divisor e o eixo (`clientY` nas
  linhas); `dropZones` ganha `top` e `bottom`; novo divisor com
  `role="separator"`, `aria-orientation`, `aria-valuenow`, `tabindex` e
  teclado (R9, R8). `Topbar.svelte` ganha o menu de orientação e o aviso
  de R12 ao lado de "Fechar divisão"; `Sidebar.svelte` marca as contas de
  todos os painéis (a em foco mais forte) e mantém `data-drop-side` com
  os quatro lados. Leitores (`MailReader`, `TalkReader`) continuam
  montados por painel com `focused` (`panes` já os mantém montados ao
  abrir/fechar, para não recarregar).
- **Dados persistidos:** nenhum arquivo do app muda. `localStorage` da
  interface: nova chave `papeo.splitLayout`
  (`{ "v": 1, "dir": "columns", "ratios": { "columns2": [0.5], "columns3":
  [0.33, 0.66], "rows2": [0.5], "rows3": [0.33, 0.66] } }`, validada na
  leitura; ilegível vale divisão igual). A chave antiga
  `papeo.splitRatio` é lida como `ratios.columns2` quando a nova não
  existe e continua sendo escrita enquanto a divisão for de 2 colunas
  (uma versão anterior volta a lê-la). `services.json`, `config.json`,
  backup e sincronização não mudam; uma versão anterior do Papeo ignora
  a chave nova.
- **Memória e hibernação** (`src-tauri/src/memory.rs`, `webviews.rs`
  `hibernate`/`reload`, `lib.rs::spawn_maintenance`): todos usam
  `Inner::on_screen`, então nenhum painel hiberna nem é recarregado;
  `webviews::hibernate` de um painel chama `leave_split` (R11).
  `Inner::pane_area` devolve a área só para quem está na divisão e
  não está recolhido. Quando recolhida (R12), as webviews dos painéis
  de trás ficam ocultas, mas continuam "na tela" (não hibernam).
  Custo: 3 WhatsApp Web podem passar de 3 GB; R15 só informa.
- **Tempo de uso** (`src-tauri/src/usage.rs`, `papeo_core::usage` com
  `usage_tick`/`UsageProbe`): já recebe a conta em foco (`active`) e a
  da janela separada em foco; nenhum código novo, só testes dos casos de
  3 painéis (R16).
- **Concorrência:** nada novo na regra. `split_*` mudam `Inner` num escopo
  curto de `AppState::lock()`, soltam e só então chamam `apply_layout`/
  `activate`/`publish`; criar webview (`add_child`) e `is_focused`
  seguem fora do lock. O arraste manda `split_ratios` por quadro
  (`requestAnimationFrame`, como hoje): até 3 `set_position`/`set_size`
  por quadro, fora do lock, sem publicar a cada quadro. `fresher()`
  em `App.svelte` continua protegendo contra estado velho no fim do arraste.
- **Segurança e privacidade:** só interface local; ids da divisão são
  conferidos contra `config.services` e contra `detached` (R5), e o
  máximo de 3 vale no backend, não só na interface. Conta separada é
  recusada ("Volte a conta para a janela principal antes de dividir a
  tela."), em vez de voltar sozinha como fazia o `split_open` da spec 30. Webviews `svc-*` não
  ganham comando nem permissão. As proporções são números validados
  (`is_finite`, intervalo).
- **Plataformas:** divisores e teclado iguais; os atalhos de foco usam ⌘⌥ no
  macOS e Ctrl+Alt no Windows (ver Perguntas). No macOS o arraste continua
  por eventos de ponteiro (nunca arraste nativo do HTML, spec 30).
- **i18n:** textos novos em `pt` e `en` (`en_app.rs` e o dicionário da
  interface): "Lado a lado" / "Side by side", "Um sobre o outro" /
  "Stacked", "Abrir em cima" / "Open above", "Abrir embaixo" / "Open
  below", "Divisão recolhida: janela pequena" / "Split collapsed: window
  too small", "Cada painel mantém a conta ativa e usa memória" / "Each
  pane keeps its account active and uses memory", rótulos ARIA dos
  divisores. `tests/i18n.test.mjs` cobre.
- **Arquitetura:** atualizar `sdd/arquitetura.md` (tela dividida, §12:
  `Snapshot.split` e comandos `split_*`) no mesmo commit; a spec 30 ganha
  nota "estendida pela 44".

## Tarefas

1. [x] `Split` generalizado e `Split::panes`/`clamp_ratios` (R1, R6, R12,
   R18) — testes em `state.rs`: 2 colunas idêntico a
   `split_panes_divide_the_area`, 2 e 3 linhas, 3 colunas, mínimos, área
   pequena (`collapsed`).
2. [x] `in_main`, `on_screen`, `pane_area`, `mark_seen`, `leave_split` por
   `panes` (R11, R14, R17) — testes: sair um painel de 3 deixa 2; de 2
   fecha; `mark_seen` nos três.
3. [x] `split_place`, `split_dir`, `split_ratios` e compatibilidade de
   `split_open`/`split_ratio`; validação (3 no máximo, sem repetida, sem
   separada) (R3–R5) — testes em `webviews.rs`/`state.rs` e
   `tests/capabilities.test.mjs`.
4. [x] Interface: orientação, áreas de soltar com 4 lados, divisores e
   teclado, atalhos de foco, aviso de recolhida (R2–R4, R8–R10, R12) —
   `pnpm check`, mock `?demo` (1280×800 e 960×600, claro e escuro,
   teclado, Playwright com arraste por ponteiro).
5. [x] Persistência `papeo.splitLayout` e leitura de `papeo.splitRatio`
   (R7, R19) — teste de `src/lib` (função pura de leitura, entradas
   inválidas e antigas).
6. [x] Aviso de 3 painéis e memória somada (R15) — conferência no app e
   mock.
7. [x] Tempo de uso com 3 painéis (R16) — teste em `usage.rs`/`papeo_core::usage`
   (`usage_tick` com o painel em foco mudando).
8. [x] Bloqueio e janela separada com a divisão (R5, R20) — testes de
   `leave_split` na separação e `apply_layout` com `locked`.
9. [x] Textos pt/en; `arquitetura.md`; nota na spec 30 (R1) —
   `tests/i18n.test.mjs`.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | testes `state.rs` `split_in_rows_and_three_panes`, `split_place_validates_and_places`; mock `?demo&dividida=3` e `?dividida=linhas` (1280×800, claro/escuro) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H1) |
| R2 | `placeAccount`/`openPicker` (`App.svelte`): menu com "Lado a lado"/"Um sobre o outro" e a última orientação de `papeo.splitLayout`; arraste por ponteiro no mock com as 4 áreas em cruz ("Abrir embaixo" → 2 linhas) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H1) |
| R3 | teste `split_place_validates_and_places` (terceiro na orientação atual; painel sob o cursor troca a conta); mock: "Dividir a tela" com 2 painéis acrescentou o Telegram; arraste sobre o painel do meio trocou a conta | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H2) |
| R4 | botão "Trocar para lado a lado/um sobre o outro" (`toggleDir` → `split_dir`); mock: linhas → colunas sem recarregar os leitores; teste (2 painéis, lado da outra orientação) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H3) |
| R5 | teste `split_place_validates_and_places` (quarto painel, repetida, separada, inexistente recusados); interface oferece só contas livres | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H2) |
| R6 | testes `split_minimum_and_collapsed` e `tests/split-layout.test.mjs` (20%, 320/240 px); mock 1280×800: 3 colunas de 336 px, divisores de 6 px | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H4) |
| R7 | `tests/split-layout.test.mjs` (`parseLayout`/`saveLayout` por combinação); mock: `papeo.splitLayout` gravado após teclado e troca de orientação | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H4) |
| R8 | `tests/split-layout.test.mjs` (`evenNeighbors`); mock: Enter no divisor voltou a 33% | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H4) |
| R9 | mock: divisor com `role="separator"`, `tabindex=0`, `aria-orientation`, `aria-valuenow`; setas/Shift/Home/End respeitando o mínimo (35% máx. e 32% mín. com 3 colunas em 1020 px) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H4) |
| R10 | mock: Ctrl+Alt+→ passou o foco ao painel seguinte; Shift aceito (não testado contra driver Intel); macOS ⌘⌥ só com o foco na interface (sem item no menu nativo) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H5) |
| R11 | teste `leaving_a_pane_keeps_the_others` (3 → 2 renormalizado, 2 → fecha, foco no vizinho) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H7) |
| R12 | teste `collapsed_split_shows_only_the_focused_pane`; mock 960×600 com 3 colunas: só o painel em foco e o aviso "Divisão recolhida: janela pequena" | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H6) |
| R13 | teste `split_minimum_and_collapsed` (700×540: 2 colunas e 2 linhas cabem, 3 recolhem); mock 960×600 com 2 linhas | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H6) |
| R14 | testes `leaving_a_pane_keeps_the_others`/`collapsed_split…` (`on_screen` de todos os painéis, inclusive recolhidos); `memory.rs`/`hibernate` usam `on_screen` (sem mudança) | não verificado | não verificado |
| R15 | mock: aviso único ao chegar a 3 painéis; memória somada na dica de "Fechar divisão" ("The 3 panes use 1.1 GB") — ver Perguntas | não verificado | não verificado |
| R16 | teste `papeo_core::usage::split_counts_only_the_focused_pane` | não verificado | não verificado |
| R17 | teste `every_pane_marks_its_chat_seen` | não verificado | não verificado |
| R18 | teste `split_panes_divide_the_area` (mesmos retângulos da spec 30) e o espelho em `tests/split-layout.test.mjs`; sem divisão, nenhuma medição extra (`watchMemory` só com divisão) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H1, H2) |
| R19 | `tests/split-layout.test.mjs` (chave antiga como `columns2`, inválida vale 50%) | não verificado | não verificado |
| R20 | sem mudança: `apply_layout` continua escondendo tudo com `locked`/`overlay`; **não verificado** no app nativo | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual H7) |
