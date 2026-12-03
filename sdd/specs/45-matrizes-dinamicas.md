# 45 — Matrizes dinâmicas nas planilhas

- **Estado:** aprovada
- **Versão:** —
- **Relacionadas:** 35 (planilhas), 20 (idiomas)

## Problema

Hoje uma fórmula que devolve vários valores (`FILTRO`, `ÚNICO`,
`CLASSIFICAR`, `SEQUÊNCIA`) não funciona no Papeo: o motor não calcula a
fórmula de matriz (`calc.rs`, `formula_of` devolve `None`) e ela aparece
como "não calculada pelo Papeo" (spec 35, R14). A pessoa vê o último valor
que o Excel gravou e, se mudar um dado de origem, o resultado não acompanha.
Digitar uma dessas fórmulas no Papeo também não faz nada útil. Planilhas de
hoje, feitas no Excel 365, usam isso o tempo todo.

## Fora do escopo

- `.ods`: o app não lê nem grava `.ods` (spec 35, fora do escopo); esta
  especificação não muda isso.
- Fórmulas de matriz antigas (Ctrl+Shift+Enter, `t="array"` sem `cm`):
  continuam como hoje (preservadas, valor gravado mostrado; spec 35 R9, R14).
- Funções de matriz fora da primeira leva: `LET`, `LAMBDA` e derivadas
  (`MAP`, `REDUCE`, `SCAN`, `BYROW`, `BYCOL`, `MAKEARRAY`), `VSTACK`,
  `HSTACK`, `TOCOL`, `TOROW`, `WRAPCOLS`, `WRAPROWS`, `TAKE`, `DROP`,
  `CHOOSECOLS`, `CHOOSEROWS`, `EXPAND`, `TEXTSPLIT`, `SORTN`. Valem R14 e R9
  de 35 (valor gravado aparece, fórmula é preservada).
- Operador `@` (interseção implícita) e a função `SINGLE`: ver Perguntas.
- Tabelas do Excel com colunas calculadas, `#` em nomes definidos e em
  formatação condicional.
- Criar fórmula que "derrama" por cima de células mescladas (dá `#DESPEJAR!`,
  como no Excel).

## Requisitos

- **R1.** Quando a pessoa confirmar uma fórmula cujo resultado tem mais de
  uma célula (matriz de 1×1 não conta), o Papeo deve gravar o resultado na
  célula da fórmula e nas células vizinhas à direita e abaixo ("área
  derramada"), sem mudar a fórmula digitada.
- **R2.** O Papeo deve calcular `FILTER` (`FILTRO`), `UNIQUE` (`ÚNICO`),
  `SORT` (`CLASSIFICAR`), `SORTBY` (`CLASSIFICARPOR`) e `SEQUENCE`
  (`SEQUÊNCIA`) com o mesmo resultado do Excel, em todos os argumentos
  opcionais (`se_vazio`, `por_coluna`, `exatamente_uma_vez`, `ordem`,
  `linhas`, `colunas`, `início`, `etapa`).
- **R3.** Se `FILTER` não achar nenhuma linha e `se_vazio` não existir,
  então o Papeo deve devolver `#CALC!`; se existir, deve devolver o valor
  dele.
- **R4.** Se os argumentos de uma dessas funções tiverem formas
  incompatíveis (por exemplo, `FILTER` com condição de tamanho diferente
  dos dados) ou valores inválidos (`SEQUENCE` com linhas ou colunas menores
  que 1), então o Papeo deve devolver o erro que o Excel devolve (`#VALOR!`
  ou `#NÚM!` conforme o caso).
- **R5.** O Papeo deve aceitar o operador `#` depois de uma referência de
  célula (`A2#`, `Plan1!A2#`) como "toda a área derramada de A2", calculá-lo
  e escrevê-lo de volta igual. Se A2 não tiver área derramada, então
  `A2#` deve valer `#REF!`.
- **R6.** Se a área derramada tiver uma célula ocupada por valor, texto ou
  fórmula, ou estiver sobre células mescladas, então o Papeo deve mostrar
  `#DESPEJAR!` (`#SPILL!` em inglês) na célula da fórmula, não deve gravar
  nada nas vizinhas e deve dizer, ao passar o mouse ou selecionar a célula,
  o motivo e a primeira célula que atrapalha.
- **R7.** Quando a pessoa esvaziar ou mover a célula que atrapalhava, o
  Papeo deve recalcular a fórmula e derramar o resultado, sem a pessoa
  editar a fórmula.
- **R8.** Se a área derramada passar da última linha ou coluna da aba, ou
  de 1 milhão de células (ver Perguntas), então o Papeo deve mostrar
  `#DESPEJAR!`.
- **R9.** Se duas fórmulas quiserem derramar sobre a mesma célula, então o
  Papeo deve manter a mais antiga na ordem de cálculo e mostrar `#DESPEJAR!`
  na outra, de forma estável (sem trocar de lugar a cada recálculo).
- **R10.** Quando um dado de que a fórmula depende mudar, o Papeo deve
  recalcular a fórmula e ajustar a área derramada (crescer, encolher ou
  mudar valores), esvaziando as células que saíram dela. As fórmulas que
  usam qualquer célula da área, ou `A2#`, devem ser recalculadas também.
- **R11.** O Papeo não deve deixar a pessoa digitar, colar ou apagar numa
  célula derramada (que não é a de origem): a ação não muda nada e o
  Papeo avisa que a célula faz parte de uma matriz dinâmica e diz onde fica
  a origem.
- **R12.** Quando a pessoa apagar, substituir ou desfazer a fórmula da
  célula de origem, o Papeo deve esvaziar toda a área derramada; desfazer e
  refazer devem restaurar a fórmula e a área.
- **R13.** Enquanto uma célula derramada estiver selecionada, a barra de
  fórmula deve mostrar a fórmula da origem, em texto não editável, e a
  grade deve contornar a área derramada. A origem continua editável.
- **R14.** Quando o Papeo abrir um `.xlsx` com fórmulas dinâmicas (célula
  com `cm` ligado ao metadado `XLDAPR`, `<f t="array" ref="…">`), o Papeo
  deve tratá-las como R1: mostrar o valor gravado de cada célula da área,
  marcar as células derramadas como somente leitura e recalcular a origem
  quando um dado mudar.
- **R15.** Ao salvar, o Papeo deve gravar a origem com `cm`, `<f t="array">`
  e `ref` com o tamanho atual da área; as células derramadas com só o valor
  (sem `<f>`); e o `xl/metadata.xml` com o metadado de matriz dinâmica,
  criando-o (com o tipo em `[Content_Types].xml` e a relação em
  `workbook.xml.rels`) se o arquivo não tiver. Tudo o mais fica intacto
  (spec 35, R9).
- **R16.** O Papeo deve gravar os nomes de função no arquivo como o Excel:
  `_xlfn._xlws.FILTER`, `_xlfn._xlws.SORT`, `_xlfn.UNIQUE`,
  `_xlfn.SORTBY`, `_xlfn.SEQUENCE` e `_xlfn.ANCHORARRAY(A2)` para `A2#`, e
  deve ler essas formas, com ou sem os prefixos, em maiúsculas ou
  minúsculas.
- **R17.** Enquanto o Papeo estiver em português, as fórmulas devem usar
  `FILTRO`, `ÚNICO`, `CLASSIFICAR`, `CLASSIFICARPOR` e `SEQUÊNCIA` e o erro
  `#DESPEJAR!`; em inglês, os nomes em inglês e `#SPILL!`. O arquivo sempre
  guarda a forma em inglês (spec 35, R12). A digitação sem acento
  (`UNICO`, `SEQUENCIA`) deve ser aceita e reescrita com acento.
- **R18.** Se uma fórmula dinâmica do arquivo usar função que o Papeo ainda
  não calcula (por exemplo `LET`, `VSTACK`), então o Papeo deve mostrar os
  valores gravados na origem e na área, manter a fórmula e o `ref`
  gravados e não recalcular essa área (spec 35, R14).
- **R19.** Se o `metadata.xml`, o `cm` ou o `ref` de uma fórmula dinâmica
  estiver inconsistente (índice inexistente, `ref` fora da aba, área
  sobreposta a outra), então o Papeo deve tratá-la como R18 e salvar os
  bytes originais da célula, sem corromper o arquivo.
- **R20.** Quando a pessoa inserir ou excluir linhas ou colunas que tocam
  uma área derramada, o Papeo deve ajustar as referências da fórmula
  (spec 35, R10), recalcular e derramar de novo; não deve recusar a
  operação como faz para fórmula de matriz antiga.
- **R21.** Quando a pessoa copiar a origem e colar, o Papeo deve colar a
  fórmula (referências relativas deslocadas), que derrama no destino;
  copiar células derramadas leva só os valores. Copiar para texto
  separado por tabulação leva os valores mostrados (spec 35, R7).
- **R22.** O Papeo deve recalcular uma fórmula dinâmica sobre 100 mil linhas
  (`FILTER` com uma condição, `SORT`, `UNIQUE`) em até 200 ms (release,
  máquina de referência) e, ao editar uma célula, recalcular só as
  fórmulas que dependem dela e as áreas cujo resultado mudou (spec 35, R17).
  A interface deve receber só as células visíveis da área (spec 35, R18).
- **R23.** Os avisos novos (célula derramada somente leitura, motivo do
  `#DESPEJAR!`) devem seguir o idioma do Papeo (spec 20).
- **R24.** Quando a pessoa salvar como `.csv`, o Papeo deve gravar os
  valores da área derramada como aparecem na grade (spec 35, R26).

## Perguntas

Respondidas pelo Ygor em 2026-12-02: valem as recomendações, salvo
decisão anotada no item.

- [x] **Quais funções entram?** Recomendação: só as cinco do pedido mais o
  `#`. Toda função que já devolve matriz (`TRANSPOR`, `PROCX` com intervalo,
  `ÍNDICE` de linha inteira, operações entre faixas) passa a derramar pelo
  R1, sem trabalho extra. `ALEATÓRIOMATRIZ` (`RANDARRAY`), `VSTACK`,
  `HSTACK`, `TOCOL`, `TAKE`, `DROP` ficam para a etapa seguinte; `LET` e
  `LAMBDA` exigem escopo de nomes no analisador e ganham spec própria.
  (Responde: Ygor.)
- [x] **`@` (interseção implícita) e `SINGLE`?** O Excel grava `_xlfn.SINGLE`
  quando uma fórmula antiga usaria interseção implícita. Recomendação:
  ler e escrever `@` e `SINGLE` sem mudar o texto, e calcular como valor
  único (primeiro elemento da linha ou coluna da célula), em R1 como
  extensão. Se ficar caro, deixar para a etapa seguinte e tratar como R18.
- [x] **Criar `metadata.xml` num arquivo que não tem?** Sem ele o Excel
  abre a fórmula como matriz antiga, com chaves, que não cresce.
  Recomendação: criar (R15), mas só entregar depois de abrir os arquivos
  gerados num Excel de verdade e confirmar que mostram a fórmula sem chaves
  e a área derramada. Se isso não puder ser confirmado, gravar fórmula
  nova como matriz antiga (`t="array"` sem `cm`, com o `ref` exato) e
  avisar a limitação ao entregar.
- [x] **Limite de células da área.** Recomendação: 1 milhão de células
  (o mesmo de spec 35, R19), acima disso `#DESPEJAR!`. O Excel só limita
  pela aba; o limite protege a memória.
- [x] **Qual arquivo de referência?** Recomendação: Ygor salvar, num Excel
  365 e num Excel pt-BR, um `.xlsx` sintético com cada função, um
  `#DESPEJAR!`, um `A2#` e uma área que muda de tamanho; entra em
  `crates/papeo-office/tests/` e confere também os nomes em português
  (hoje de memória, spec 35, anexo A).
- [x] **Ordenação de texto em `SORT` e `UNIQUE`.** O Excel ignora
  maiúsculas e usa a ordem do sistema. Recomendação: sem diferenciar
  maiúsculas e minúsculas, ordem Unicode por caractere, a mesma já
  usada pelo `PROCX` e `CORRESP` do Papeo (a confirmar em `lookup.rs`),
  diferença com o Excel por idioma registrada como limitação.
- [x] **`.ods`.** O app não suporta (spec 35). Recomendação: manter fora; se
  um dia entrar, vira spec própria (o ODF guarda `table:number-matrix-*`).

## Design

- **Estado atual (conferido no código):**
  - `formula/value.rs` já tem `Value::Array` (`Rc<Array>`, linhas ×
    colunas) e `ErrorKind::Spill` (`#SPILL!`/`#DESPEJAR!`) e
    `ErrorKind::Calc` (`#CALC!`); falta usá-los.
  - `formula/eval.rs` já faz operações elemento a elemento entre
    matrizes e escalares (a condição de `FILTER(A2:A9;B2:B9>5)` já
    funciona) e os blocos `{1,2;3,4}`; funções que devolvem matriz já
    existem (`TRANSPOSE`, `XLOOKUP` em `functions/lookup.rs`).
  - `functions/lookup.rs` é o roteador `call` por nome em inglês; as
    funções novas entram numa família nova `functions/dynarray.rs`
    registrada em `functions/mod.rs`.
  - `calc.rs`: `formula_of` devolve `None` para `FormulaKind::Array`, que
    vira "não calculada" (`uncalculated`). O grafo (`index_cell`,
    `precedents`, `dynamic`) registra o que a fórmula lê; falta o
    inverso (área escrita pela fórmula).
  - `grid.rs`: `FormulaKind::Array` marca a célula do canto; `read.rs`
    (`formula_kind`) lê `t="array"` e `ref`; o `ref` das matrizes
    antigas já vive em `Extras.arrays` (`workbook/layout.rs`), usado
    para recusar apagar parte da matriz (`Blocked::ArrayFormula`).
  - `write.rs` (`revalue_cell`) já troca o valor da fórmula mantendo
    `<f>` e os demais filhos byte a byte e deixa `cm` na abertura da
    célula; só devolve a célula intacta se houver `vm`. Falta atualizar
    o `ref` do `<f>` e gravar as células da área.
  - `formula/locale.rs`: `function_to_en` tira um prefixo só
    (`_XLFN.` ou, se não houver, `_XLWS.`); `_xlfn._xlws.FILTER` precisa
    tirar os dois. `FUNCTIONS` é a tabela (inglês, português, exige
    `_xlfn.`); `printer.rs` escreve `_xlfn.` por `needs_xlfn`.
  - `formula/parser.rs` trata `#` só como início de erro literal (linhas
    301 e 655); falta o `#` pós-fixo depois de referência.
- **Módulos:**
  - `formula/ast.rs`: nova variante `Expr::SpillRef(Box<Expr>)` (para
    `A2#`); `ast.rs`, `adjust.rs`, `printer.rs` e `parser.rs` passam a
    tratá-la (inclusive em inserir/excluir, R20). O arquivo guarda
    `ANCHORARRAY(A2)`; na tela vira `A2#`.
  - `formula/functions/dynarray.rs` (novo): `FILTER`, `UNIQUE`, `SORT`,
    `SORTBY`, `SEQUENCE`; regras de R2–R4, comparação de valores igual à
    de `lookup.rs`. Testes de unidade no padrão de `functions/testing.rs`.
  - `formula/locale.rs`: cinco entradas em `FUNCTIONS` (`FILTER` /
    `FILTRO` / `_xlfn._xlws.`, `UNIQUE` / `ÚNICO`, `SORT` / `CLASSIFICAR`
    / `_xlfn._xlws.`, `SORTBY` / `CLASSIFICARPOR`, `SEQUENCE` /
    `SEQUÊNCIA`) e `ANCHORARRAY`. A tabela precisa distinguir `_xlfn.` de
    `_xlfn._xlws.` (hoje só um booleano). Verificar que o analisador
    aceita letras acentuadas em nome de função e testar com e sem acento
    (R17).
  - `calc.rs`: depois de calcular uma fórmula, se o resultado for
    `Value::Array` maior que 1×1, o motor tenta reservar a área:
    (a) fora da aba ou maior que o limite → `#SPILL!`; (b) alguma célula
    com valor, texto, fórmula, mescla ou área de outra origem → `#SPILL!` e
    guarda a primeira célula que atrapalha para a mensagem; (c) livre →
    grava os valores nas células da área (só as que mudaram) e guarda o
    retângulo da origem. Mapa novo `spills: HashMap<CellId, Range>` e
    mapa inverso por linha para achar rápido "esta célula está numa
    área?" (R9, R11).
  - Dependências: a origem depende da área *pretendida* quando está em
    `#SPILL!` (registrada em `index`, para R7); quem lê uma célula da
    área ou `A2#` depende da origem. Quando a área muda de tamanho, as
    células que saíram ou entraram contam como alteradas para o
    recálculo incremental (R10). Ciclo (a fórmula lê a própria área)
    segue a regra de referência circular já existente em `calc.rs`.
  - `workbook.rs` e `workbook/layout.rs`: `set` de uma célula numa área
    derramada devolve `Error::Blocked(Blocked::Spill)` (código novo,
    traduzido em `src/lib/sheet/errors.ts`; R11); `set` na origem
    esvazia a área (R12; hoje só `Extras.arrays` é limpo em
    `workbook.rs`, linha ~518). `clear_range` e as operações de
    estrutura passam a tratar origem dinâmica como fórmula comum (R20);
    a recusa de `Blocked::ArrayFormula` continua só para matriz antiga.
  - Leitura (`read.rs`, `workbook/layout.rs`): ao carregar, ler
    `xl/metadata.xml` (`futureMetadata name="XLDAPR"`, `cellMetadata`
    com `<rc t v>`); célula com `cm` que aponta para `XLDAPR` e `<f
    t="array" ref>` vira "origem dinâmica" (novo bit na tabela de
    fórmulas, `Formula` hoje tem 24 bytes: usar o `fkind` já existente,
    sem crescer a estrutura); as outras células do `ref` viram
    "derramadas" (marcadas, valor gravado mantido). Metadado ausente ou
    estranho: R19.
  - Gravação (`write.rs`): estender o recorte atual; para origem dinâmica
    reescrever só o atributo `ref` do `<f>` (resto byte a byte) e
    atualizar `<v>`; as células da área entram como edição de valor, sem
    `<f>`; células que saíram da área são apagadas como valor vazio.
    Se for preciso criar `xl/metadata.xml`, acrescentar a parte, o
    `Override` em `[Content_Types].xml` e a `Relationship` em
    `workbook.xml.rels` pelo mesmo caminho de `package.rs` usado hoje
    para `styles.xml` novo; se o arquivo já tiver `metadata.xml`
    (ex.: com tipos de dados `vm`), acrescentar o `XLDAPR` e o `<bk>`
    sem mexer no resto.
  - `src-tauri/src/sheets.rs`: `sheet_view` ganha por célula o campo
    `spill` (derramada, só leitura) e, para a janela, os retângulos de
    áreas que cruzam a vista (padrão do campo `formula` no `ViewOut`);
    `sheet_input` de célula derramada devolve a fórmula da origem e um
    sinal de somente leitura; mensagem de `#DESPEJAR!` por um campo
    `spillWhy` (célula que atrapalha) só quando o erro é pedido. Nenhum
    comando novo é necessário se isso couber nesses retornos; se for
    preciso um comando (`sheet_spill_info`), entra em `COMMANDS`
    (`build.rs`), na capability `sheets`, em `api.ts` (`sheetApi`) e
    em `devMock.ts`.
  - Interface: `src/lib/sheet/draw.ts` (contorno da área quando a
    seleção está nela; célula derramada com valor normal), `Grid.svelte`
    (bloquear edição de célula derramada, R11; aviso curto),
    `FormulaBar.svelte` (fórmula da origem em cinza, somente leitura,
    R13), `data.ts`/`mock.ts` (campo `spill`), `errors.ts` e
    `src/lib/i18n/en/sheet.ts` (frases novas; a chave é a frase em
    português). Sem `src/lib/Sheet.svelte` novo: só repassa o evento.
- **Dados persistidos:** nada novo no Papeo (sem arquivo de configuração
  novo, nada em backup ou sincronização). No `.xlsx`: `cm` na célula de
  origem, `ref` do `<f>`, `xl/metadata.xml`. Compatibilidade com
  arquivos antigos: arquivo sem `cm` segue como hoje (R14/R9 de 35);
  arquivo com `cm` e Papeo que não calcula a função segue como R18;
  nunca se regrava uma parte que a pessoa não tocou.
- **Compatibilidade com o Excel (não corromper):** o Excel só abre se
  `cm` ↔ `metadata.xml` ↔ `[Content_Types].xml` ↔ `workbook.xml.rels`
  forem coerentes, e se o `ref` cobrir exatamente a área calculada.
  Regra: qualquer dúvida na leitura vira R19 (bytes originais). Na
  gravação, o `ref` sai do resultado do último cálculo; um teste abre o
  arquivo gravado de novo com o próprio leitor e compara. A conferência
  final é abrir no Excel (ver Verificação; fica "não verificado" até
  existir).
- **Desempenho:** o cálculo da origem custa O(tamanho do resultado);
  `FILTER`, `SORT` e `UNIQUE` usam uma passada e, onde precisam
  comparar, uma ordenação estável (`UNIQUE` com tabela de dispersão,
  não O(n²)). Só células da área que mudaram de valor viram alteração
  (e dependentes). A grade lê apenas a vista (R18 de 35). Uma
  fórmula que depende de uma célula só é marcada suja uma vez, mesmo
  se a área mudar de tamanho. Teste de tempo em release (R22).
- **Comandos e permissões:** sem comando novo previsto (ver `sheets.rs`
  acima); se surgir, só na capability `sheets`, nunca em `services`.
  Contrato em `src/lib/api.ts` (`sheetApi`) e `arquitetura.md` §12/§4
  (planilhas) atualizados na entrega.
- **Concorrência:** tudo na thread própria do documento (spec 35,
  "Documento aberto"); nada de `AppState::lock()`.
- **Segurança e privacidade:** sem rede, sem macros; o que vem do
  `metadata.xml` é só lido como XML sem DTD (spec 35). Limite de
  1 milhão de células por área e profundidade de avaliação já
  existente (`MAX_LEVEL`) contra fórmula que gera trabalho
  desproporcional (`SEQUENCE(1000000;1000)` dá `#DESPEJAR!` sem alocar).
- **Plataformas:** iguais.
- **Testes com arquivos de exemplo:** (1) arquivos montados no teste
  (`crates/papeo-office/tests/xlsx.rs`, como os atuais) com origem
  dinâmica, `metadata.xml` e área; (2) arquivo real do Excel 365 e do
  pt-BR (ver Perguntas) no acervo da spec 35; (3) ida e volta: abrir,
  editar um dado, salvar, reabrir, comparar célula a célula e partes
  intactas byte a byte.

## Tarefas

1. [ ] Respostas das Perguntas e arquivo de referência do Excel (R14–R17).
2. [ ] Tabela de nomes e prefixos em `locale.rs` (`_xlfn._xlws.`,
   acentos, `ANCHORARRAY`) (R16, R17) — teste: ida e volta pt/en/arquivo
   de cada nome, com e sem acento e prefixos.
3. [ ] `Expr::SpillRef` no analisador, impressor e `adjust.rs` (R5, R20) —
   teste: `A2#` ↔ `_xlfn.ANCHORARRAY(A2)`; deslocamento ao inserir
   linhas.
4. [ ] `functions/dynarray.rs`: `SEQUENCE`, `UNIQUE`, `SORT`, `SORTBY`,
   `FILTER` (R2, R3, R4) — testes de unidade com os casos do Excel
   (opcionais, erros, `#CALC!`).
5. [ ] Reserva e escrita da área em `calc.rs`, `#DESPEJAR!` e motivo
   (R1, R6, R7, R8, R9) — testes: área livre, ocupada, liberada depois,
   fora da aba, duas origens.
6. [ ] Recálculo incremental e dependentes de área e de `#` (R10) —
   testes: dado muda, área cresce e encolhe, fórmula que lê a área e
   `A2#` acompanham; tempo em release (R22).
7. [ ] `Workbook::set`/`clear`/desfazer com área (R11, R12) — testes:
   editar célula derramada recusa; apagar origem limpa; undo/redo.
8. [ ] Leitura de `cm` e `metadata.xml` e R18/R19 (R14, R18, R19) —
   testes: arquivo montado e arquivo real; metadado inconsistente
   mantém bytes.
9. [ ] Gravação de `ref`, área e `metadata.xml` (R15) — testes: ida e
   volta; partes e células não tocadas iguais byte a byte; arquivo sem
   metadado ganha o dele; confere no Excel (manual).
10. [ ] Estrutura e colar (R20, R21, R24) — testes: inserir/excluir
    linhas na área, copiar origem e área, salvar `.csv`.
11. [ ] Interface e frases (R13, R23) — teste: `pnpm test` do
    `mock.ts`/`errors.ts`; conferência manual do contorno, barra de
    fórmula e avisos em pt e en, tema claro e escuro.
12. [ ] Atualizar `arquitetura.md` (§4 planilhas, §12 contrato do
    `sheetApi`), spec 35 (fora do escopo → remetendo a esta) e o
    índice, e preencher a Verificação.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 |  |  |  |
| R2 |  |  |  |
| R3 |  |  |  |
| R4 |  |  |  |
| R5 |  |  |  |
| R6 |  |  |  |
| R7 |  |  |  |
| R8 |  |  |  |
| R9 |  |  |  |
| R10 |  |  |  |
| R11 |  |  |  |
| R12 |  |  |  |
| R13 |  |  |  |
| R14 |  |  |  |
| R15 |  |  |  |
| R16 |  |  |  |
| R17 |  |  |  |
| R18 |  |  |  |
| R19 |  |  |  |
| R20 |  |  |  |
| R21 |  |  |  |
| R22 |  |  |  |
| R23 |  |  |  |
| R24 |  |  |  |
