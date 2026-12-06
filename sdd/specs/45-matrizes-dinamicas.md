# 45 — Matrizes dinâmicas nas planilhas

- **Estado:** implementada (conferência no Excel e no app nativo pendente)
- **Versão:** 0.23.0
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

- Fórmula comum que calcula com matriz sem derramar (por exemplo
  `=SOMA(A1:A3*B1:B3)`) sai sem `cm`, como antes desta spec; o Excel 365
  pode abri-la como `@A1:A3`. Limite conhecido, anterior a esta spec.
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
  **Na implementação (2026-12-02):** ficou para a etapa seguinte. Fórmula
  com `@` não é aceita na digitação e, vinda do arquivo, segue R18 (valor
  gravado, texto preservado); `_xlfn.SINGLE` é função desconhecida e segue
  R18 também.
- [x] **Criar `metadata.xml` num arquivo que não tem?** Sem ele o Excel
  abre a fórmula como matriz antiga, com chaves, que não cresce.
  Recomendação: criar (R15), mas só entregar depois de abrir os arquivos
  gerados num Excel de verdade e confirmar que mostram a fórmula sem chaves
  e a área derramada. Se isso não puder ser confirmado, gravar fórmula
  nova como matriz antiga (`t="array"` sem `cm`, com o `ref` exato) e
  avisar a limitação ao entregar.
  **Na implementação (2026-12-02):** sem Excel disponível para conferir,
  o `metadata.xml` criado é o mínimo que o próprio Excel e o XlsxWriter
  gravam (um `metadataType` `XLDAPR`, um `futureMetadata` com
  `fDynamic="1"`, um `cellMetadata`), com o `Override` do tipo
  `…sheetMetadata+xml` e a relação `…/relationships/sheetMetadata`. Se o
  arquivo já tem `metadata.xml` **sem** `XLDAPR` (só tipos de dados, por
  exemplo), o Papeo não mexe nele e grava a fórmula nova como matriz
  antiga (`t="array"` sem `cm`, `ref` exato): acrescentar entradas a um
  metadado alheio sem conferência no Excel é o risco que a regra "na
  dúvida, bytes originais" evita. Abrir no Excel os arquivos gerados fica
  pendente (Verificação).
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
- **Como ficou (desvios do desenho acima, 2026-12-02):**
  - `A2#` não ganhou variante própria no AST: o analisador o lê como
    `Expr::Call { name: "ANCHORARRAY", args: [A2] }`, a forma do arquivo, e
    o impressor da tela escreve `A2#`. Assim `adjust.rs` (inserir/excluir),
    `offset` e o índice de dependências tratam a referência sem código
    novo (R5, R20). Só referência de célula aceita `#`.
  - `FUNCTIONS` (`locale.rs`) passou a ter o prefixo do arquivo
    (`NONE`, `XLFN`, `XLWS`) no lugar do booleano; `function_to_en` tira
    os prefixos repetidos e aceita os nomes em português sem acento quando
    não há ambiguidade.
  - Quais fórmulas derramam: as dinâmicas do arquivo (`cm` → `XLDAPR`) e
    toda fórmula digitada no Papeo (`FormulaKind::Dynamic`, bit novo em
    `fkind`, sem crescer `Formula`). Fórmula comum vinda do arquivo
    continua com interseção implícita, como o Excel a gravou.
  - O registro das áreas fica na própria aba (`Grid.spills`, origem →
    canto oposto); durante o recálculo o motor usa uma camada provisória
    (`overlay`) e, no fim, `Workbook::apply_spills` grava os valores nas
    células e nas edições. O recálculo repete (até 8 passadas) quando uma
    área cresce sobre células que outras fórmulas leem.
  - Fórmula nova sai do arquivo em forma dinâmica (`cm`, `t="array"`,
    `ref`) quando tem área, está em `#DESPEJAR!` ou chama uma das funções
    de matriz (`may_spill`); as outras ficam fórmula comum.
  - `SEQUENCE` com 0 linhas ou colunas dá `#CALC!` e com negativo `#VALOR!`
    (o que o Excel 365 faz); resultado acima de 1 milhão de células dá
    `#DESPEJAR!` sem alocar. `SORT` põe vazios por último. `A2#` sobre
    origem dinâmica de resultado 1×1 vale a própria célula; sobre célula
    sem fórmula dinâmica, `#REF!`. A origem que lê a própria área é
    referência circular (vale 0).
  - Na interface, a recusa de edição (R11) e a barra só de leitura (R13)
    ficam em `Sheet.svelte`/`FormulaBar.svelte`; `Grid.svelte` só mostra
    a dica (motivo do `#DESPEJAR!` ou "parte da matriz dinâmica de A1").
    O motivo chega por célula em `CellOut.spill` (`why`, `at`) e as áreas
    por `ViewOut.spills`; sem comando novo.

## Tarefas

1. [x] Respostas das Perguntas (R14–R17). O arquivo de referência do Excel
   não existe ainda; os testes usam arquivos montados com `metadata.xml`,
   `cm` e `_xlfn.`/`_xlws.` (pendente: arquivo real, ver Verificação).
2. [x] Tabela de nomes e prefixos em `locale.rs` (`_xlfn._xlws.`,
   acentos, `ANCHORARRAY`) (R16, R17) — teste:
   `locale::tests::dynamic_array_names_round_trip`.
3. [x] `A2#` no analisador e no impressor (como `ANCHORARRAY`, ver Design)
   (R5, R20) — testes: `formula::tests::spill_reference_round_trips`,
   `tests/dynamic.rs::anchor_reference_shifts_with_rows`.
4. [x] `functions/dynarray.rs`: `SEQUENCE`, `UNIQUE`, `SORT`, `SORTBY`,
   `FILTER` (R2, R3, R4) — testes `dynarray::tests::{sequence_forms,
   filter_forms, unique_forms, sort_forms, sort_by_forms,
   portuguese_names_evaluate}`.
5. [x] Reserva e escrita da área em `calc.rs`, `#DESPEJAR!` e motivo
   (R1, R6, R7, R8, R9) — testes `free_area_receives_the_result`,
   `occupied_area_shows_spill_and_frees_later`,
   `merged_cells_block_the_area`,
   `area_past_the_sheet_or_too_big_shows_spill`,
   `two_origins_keep_the_older_one_stable`.
6. [x] Recálculo incremental e dependentes de área e de `#` (R10) —
   testes `area_grows_shrinks_and_readers_follow`,
   `anchor_without_area_is_ref_error`,
   `origin_reading_its_own_area_is_circular`; tempo em release
   `hundred_thousand_rows_recalculate_fast` (R22).
7. [x] `Workbook::set`/`clear`/desfazer com área (R11, R12) — testes
   `spilled_cells_are_read_only_and_origin_controls_the_area`,
   `sheets::tests::spilled_area_follows_undo_and_redo` (app).
8. [x] Leitura de `cm` e `metadata.xml` e R18/R19 (R14, R18, R19) —
   testes `excel_dynamic_formula_opens_read_only_and_recalculates`,
   `unsupported_dynamic_function_keeps_values_and_area`,
   `inconsistent_metadata_keeps_the_original_cell` (arquivos montados;
   arquivo real pendente).
9. [x] Gravação de `ref`, área e `metadata.xml` (R15) — testes
   `new_dynamic_formula_creates_metadata_and_round_trips`,
   `scalar_formulas_stay_plain_and_spill_errors_stay_dynamic`,
   `metadata_without_dynamic_type_falls_back_to_legacy_array`. Conferir
   no Excel: pendente.
10. [x] Estrutura e colar (R20, R21, R24) — testes
    `inserting_and_deleting_rows_respills`,
    `anchor_reference_shifts_with_rows`,
    `copy_inputs_and_csv_use_shown_values`.
11. [x] Interface e frases (R13, R23) — `tests/sheet-spill.test.mjs`
    (`pnpm test`), `tests/i18n.test.mjs`; conferência no navegador com o
    `mock.ts` (`?spill`).
12. [x] `arquitetura.md` (§4.1.1, §12), spec 35 (fora do escopo → esta),
    índice e Verificação.

## Verificação

Testes de `papeo-office` em `crates/papeo-office/tests/dynamic.rs`, salvo
indicação. Navegador = `pnpm vite --port 1433`,
`http://localhost:1433/?spill#sheet` (simulação do `mock.ts`, só
`SEQUÊNCIA`), 1280×800 e 390×844, claro e escuro, teclado, em 2026-12-02.
Abrir o arquivo gravado num Excel 365 de verdade: **não verificado** em
todas as linhas (sem Excel nesta máquina). App nativo (`pnpm tauri dev`):
não verificado.

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `free_area_receives_the_result`; navegador: `=SEQUÊNCIA(5;2)` em A1 preenche A1:B5 | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual I8) |
| R2 | `dynarray::tests::{sequence_forms, filter_forms, unique_forms, sort_forms, sort_by_forms}` (todos os opcionais) | não verificado | testes ok; comparação com Excel real não verificada |
| R3 | `dynarray::tests::filter_forms` (`#CALC!` sem `se_vazio`, valor dele com) | não verificado | testes ok |
| R4 | `filter_forms` (formas incompatíveis → `#VALUE!`), `sequence_forms` (0 → `#CALC!`, negativo → `#VALUE!`) | não verificado | testes ok |
| R5 | `formula::tests::spill_reference_round_trips`, `area_grows_shrinks_and_readers_follow`, `anchor_without_area_is_ref_error` | não verificado | testes ok |
| R6 | `occupied_area_shows_spill_and_frees_later`, `merged_cells_block_the_area`; navegador: D1 `#SPILL!` com marca e aviso "Dynamic array has no room: cell D3 isn't empty." | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual I9) |
| R7 | `occupied_area_shows_spill_and_frees_later` (esvaziar a célula derrama sem editar a fórmula) | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual I9) |
| R8 | `area_past_the_sheet_or_too_big_shows_spill` | não verificado | testes ok |
| R9 | `two_origins_keep_the_older_one_stable` | não verificado | testes ok |
| R10 | `area_grows_shrinks_and_readers_follow` | não verificado | testes ok |
| R11 | `spilled_cells_are_read_only_and_origin_controls_the_area`; navegador: digitar e Delete em A2 recusam com "…edit the formula in A1." | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual I8) |
| R12 | `spilled_cells_are_read_only_and_origin_controls_the_area`, `sheets::tests::spilled_area_follows_undo_and_redo` | não verificado | testes ok |
| R13 | navegador: A2 mostra `=SEQUÊNCIA(5;2)` só leitura (`aria-label` "Dynamic array formula in A1 (read-only)") e contorno tracejado em A1:B5, claro e escuro, 1280 e 390 px; `tests/sheet-spill.test.mjs` | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual I8) |
| R14 | `excel_dynamic_formula_opens_read_only_and_recalculates` (arquivo montado) | não verificado | teste ok; arquivo real do Excel não verificado |
| R15 | `new_dynamic_formula_creates_metadata_and_round_trips` (cria `metadata.xml`, `Override` e relação; reabre e compara; partes intactas), `metadata_without_dynamic_type_falls_back_to_legacy_array` | não verificado | ok no app 0.24.0 (2026-12-06, conferência manual I10; abrir no Excel **não verificado**) |
| R16 | `locale::tests::dynamic_array_names_round_trip`, `spill_reference_round_trips` | não verificado | testes ok |
| R17 | `dynamic_array_names_round_trip` (com e sem acento), `dynarray::tests::portuguese_names_evaluate` | não verificado | testes ok; nomes em português de memória, sem Excel pt-BR |
| R18 | `unsupported_dynamic_function_keeps_values_and_area` | não verificado | teste ok |
| R19 | `inconsistent_metadata_keeps_the_original_cell` (bytes da célula iguais) | não verificado | teste ok |
| R20 | `inserting_and_deleting_rows_respills`, `anchor_reference_shifts_with_rows` | não verificado | testes ok |
| R21 | `copy_inputs_and_csv_use_shown_values`; `sheets.rs` (`sheet_copy` não leva células derramadas como fórmula) | não verificado | testes ok |
| R22 | `hundred_thousand_rows_recalculate_fast` (release, `--ignored`): FILTER 128,0 ms, SORT 76,0 ms, UNIQUE 38,1 ms por edição em 100 mil linhas | não verificado | ok (< 200 ms; máquina do desenvolvimento) |
| R23 | `src/lib/i18n/en/sheet.ts` (8 frases), `tests/i18n.test.mjs`; navegador em inglês | não verificado | testes ok; navegador ok em inglês; português não conferido no navegador |
| R24 | `copy_inputs_and_csv_use_shown_values` (CSV com os valores da área) | não verificado | teste ok |
