# 35 — Planilhas

- **Estado:** implementada
- **Versão:** 0.20.0
- **Relacionadas:** 05, 06, 20, 21

## Problema

Planilhas chegam o tempo todo por e-mail e mensageiro, e o Papeo só sabe
guardá-las em Downloads (no Windows nem mostra; spec 21). Para mudar um
valor é preciso abrir o Excel, pesado e pago, ou subir o arquivo para um
site, o que tira os dados do computador. Primeiro passo para o Papeo virar
uma suíte leve: editar `.xlsx` localmente, sem programa extra, sem
estragar o que o arquivo já tem.

## Fora do escopo

- Criar ou editar gráficos, tabelas dinâmicas, imagens e formas (o que já
  existe no arquivo é preservado; R9).
- Macros: nunca são executadas.
- Matrizes dinâmicas (`FILTRO`, `ÚNICO`, `CLASSIFICAR`, fórmulas que
  "derramam" para as células vizinhas): especificadas e implementadas na
  [spec 45](45-matrizes-dinamicas.md). As funções de matriz fora da
  primeira leva da 45 seguem R14 e R9 (o valor gravado pelo Excel
  aparece, e a fórmula é preservada).
- `.xls` (binário antigo), `.ods`, `.numbers` e arquivos protegidos por
  senha.
- Impressão e exportação para PDF.
- Coautoria, sincronização e comentários em conversa.
- Buscar dados de fora (links para outras pastas, consultas web).
- Documentos de texto (`.docx`): especificação própria depois.

## Requisitos

- **R1.** Quando a pessoa escolher "Nova planilha" (Início, paleta de
  comandos ou menu), o Papeo deve abrir o editor com uma pasta vazia de uma
  aba.
- **R2.** Quando a pessoa abrir um `.xlsx` pelo botão Abrir, arrastando o
  arquivo para o editor ou por "Editar no Papeo" num anexo do leitor de
  e-mail ou na janela de anexos, o Papeo deve mostrá-lo no editor.
- **R3.** O editor deve aceitar valores e fórmulas digitados na célula ou
  na barra de fórmula, mostrar na célula o valor calculado e na barra a
  fórmula, e recalcular as células dependentes a cada mudança.
- **R4.** O editor deve oferecer negrito, itálico, sublinhado, cor do texto
  e do fundo, alinhamento, quebra de texto e formato de número (geral,
  número, moeda, porcentagem, data e hora).
- **R5.** O editor deve permitir inserir e excluir linhas e colunas,
  mudar largura e altura, congelar linhas e colunas, mesclar células e
  criar, renomear, reordenar e excluir abas.
- **R6.** O editor deve ter desfazer e refazer (Ctrl+Z, Ctrl+Y; ⌘ no Mac)
  para toda edição da sessão.
- **R7.** Copiar e colar entre o Papeo e o Excel ou o Google Planilhas deve
  levar os valores como texto separado por tabulação; dentro do Papeo deve
  levar também fórmulas e formatos.
- **R8.** Salvar (Ctrl+S) deve gravar no mesmo arquivo; "Salvar como" deve
  pedir outro nome. Uma planilha nova ou vinda de anexo sempre pede o local
  na primeira gravação (padrão: Downloads). Se o arquivo mudou no disco
  depois de aberto ou da última gravação, salvar deve perguntar antes de
  sobrescrever; "Salvar como" com um nome sem extensão não deve sobrescrever
  o arquivo que já existe com a extensão completada (revisão 2026-12).
- **R9.** Ao salvar, o Papeo deve manter intacto tudo o que a pessoa não
  editou: gráficos, imagens, notas, validação de dados, filtros, tabelas
  dinâmicas, macros, partes desconhecidas e as próprias células não
  editadas.
- **R10.** Quando a pessoa inserir ou excluir linhas, colunas ou abas, o
  Papeo deve ajustar as referências que conhece: fórmulas, nomes
  definidos, mesclas, formatação condicional, validação, filtro, links e
  séries de gráficos.
- **R11.** Se uma inserção ou exclusão atingir conteúdo cujas referências
  o Papeo não sabe ajustar (por exemplo, tabela dinâmica), então o Papeo
  deve avisar antes, dizendo o que pode ficar desalinhado, e oferecer
  Cancelar ou Continuar.
- **R12.** Enquanto o Papeo estiver em português, as fórmulas devem usar
  os nomes do Excel em português (`SOMA`, `PROCV`, `SE`), a vírgula
  decimal e o `;` como separador de argumentos; em inglês, os nomes e
  separadores em inglês. O arquivo sempre guarda a forma em inglês, como
  o Excel.
- **R13.** Cada função que o Papeo calcula deve dar o mesmo resultado do
  Excel. A meta é cobrir o máximo possível das funções do Excel; o anexo A
  é a primeira leva, obrigatória na primeira versão, e as demais entram
  por ordem de uso.
- **R14.** Se a fórmula usar uma função que o Papeo ainda não calcula, então o
  Papeo deve mostrar o último valor que o Excel gravou no arquivo, marcar a
  célula como "não calculada pelo Papeo" e manter a fórmula ao salvar.
- **R15.** Se a pessoa fechar o editor ou sair do Papeo com mudanças não
  salvas, então o Papeo deve perguntar: Salvar, Descartar ou Cancelar.
- **R16.** Quando abrir um arquivo grande, o Papeo deve continuar
  respondendo e mostrar o progresso. Na máquina de referência, um arquivo
  de 100 mil linhas × 10 colunas deve abrir em até 1 s.
- **R17.** Depois de editar uma célula, o resultado deve aparecer em até
  16 ms quando as células que dependem dela somarem até 10 mil; o tempo
  não deve crescer com o tamanho total da pasta.
- **R18.** A rolagem deve seguir o gesto sem travar em planilhas de 100 mil
  linhas: a tela só recebe as células visíveis.
- **R19.** Uma planilha com 1 milhão de células preenchidas deve ocupar no
  máximo 40 MB de memória no editor.
- **R20.** Enquanto nenhuma planilha estiver aberta, o Papeo não deve
  manter memória, janela nem tarefa do editor; fechar a última planilha
  deve liberar tudo.
- **R21.** O editor não deve acessar a rede, executar macros nem seguir
  links externos da planilha. O arquivo só sai do computador pela ação da
  própria pessoa (por exemplo, anexar num e-mail).
- **R22.** Se o arquivo estiver corrompido, protegido por senha, não for
  `.xlsx` ou passar do limite descompactado (500 MB), então o Papeo deve
  dizer o motivo e não deve alterar o arquivo.
- **R23.** Enquanto o app estiver bloqueado (spec 05), as janelas de
  planilha devem ficar cobertas e nenhum arquivo deve abrir.
- **R24.** Menus, avisos e diálogos do editor devem seguir o idioma do
  Papeo (spec 20).
- **R25.** Quando a pessoa abrir um `.csv`, o Papeo deve mostrá-lo no
  editor, detectando o separador (`;`, `,` ou tabulação, ou a linha
  `sep=` do Excel) e a codificação (UTF-8, com ou sem BOM, UTF-16 com BOM
  ou Windows-1252), e convertendo números, porcentagens e datas conforme o
  idioma do Papeo. Texto que começa com `=`, números com zero à esquerda e
  números de mais de 15 dígitos continuam texto (nada de fórmula vinda de
  fora, R21; CEP, CPF e chaves não perdem dígitos). Arquivos acima de
  100 MB são recusados.
- **R26.** Quando a pessoa salvar como `.csv`, o Papeo deve gravar os
  valores da aba ativa em UTF-8 com BOM, com `;` em português e `,` em
  inglês, e avisar antes que fórmulas, formatos e as outras abas não vão
  para o arquivo. Os valores vão como aparecem na grade. O aviso aparece
  uma vez por janela, arquivo e aba (gravar outra aba no mesmo `.csv`
  pergunta de novo); o documento continua inteiro na janela até ela
  fechar. Depois da gravação a janela conta como salva, como no Excel:
  fechar não pergunta de novo (decisão aceita: o aviso já disse o que fica
  de fora).
- **R27.** Na instalação, o Papeo deve se registrar no sistema como app
  capaz de abrir `.xlsx` e `.csv` ("Abrir com"), sem tomar o lugar do
  programa padrão escolhido pela pessoa.
- **R28.** Quando o sistema pedir para o Papeo abrir um arquivo (duplo
  clique, "Abrir com", arrastar para o ícone), o Papeo deve abri-lo numa
  janela de planilha, usando a instância que já está rodando; se o app
  estiver bloqueado (spec 05), o arquivo deve abrir só depois do
  desbloqueio.
- **R29.** A barra lateral deve ter o item "Documentos", abaixo de
  Tarefas, com uma tela que cria e abre planilhas (e, no futuro, outros
  documentos do Papeo). Os botões de planilha não ficam no Início.
- **R30.** Quando a pessoa abrir ou salvar um arquivo do disco no editor, o
  Papeo deve pô-lo no topo da lista de recentes (até 20, sem repetir),
  mostrada na tela Documentos com nome, pasta, quando foi aberto e se
  ainda existe; clicar abre, e há "Mostrar na pasta", "Remover da lista"
  e "Limpar lista". O Início pode mostrar a mesma lista num cartão
  (spec 34), que some enquanto a lista está vazia.
- **R31.** A lista de recentes deve ficar só neste computador (fora da
  sincronização e dos backups de configuração) e não deve aparecer nem
  abrir nada enquanto o app estiver bloqueado. Anexos abertos do e-mail
  não entram na lista.

### Anexo A — funções da primeira versão (proposta)

- **Matemática:** SOMA, SOMASE, SOMASES, SOMARPRODUTO, MÉDIA, MÉDIASE,
  MÉDIASES, MÍNIMO, MÁXIMO, MÍNIMOSES, MÁXIMOSES, ARRED, ARREDONDAR.PARA.CIMA,
  ARREDONDAR.PARA.BAIXO, TRUNCAR, INT, ABS, MOD, POTÊNCIA, RAIZ, PI,
  ALEATÓRIO, ALEATÓRIOENTRE, SUBTOTAL, AGREGAR.
- **Contagem e estatística:** CONT.NÚM, CONT.VALORES, CONTAR.VAZIO,
  CONT.SE, CONT.SES, MED, MODO, DESVPAD, DESVPADP, VAR, MAIOR, MENOR,
  ORDEM.
- **Lógica:** SE, SES, E, OU, NÃO, XOU, SEERRO, SENÃODISP, VERDADEIRO,
  FALSO, PARÂMETRO.
- **Procura:** PROCV, PROCH, PROCX, CORRESP, CORRESPX, ÍNDICE, ESCOLHER,
  DESLOC, INDIRETO, LIN, COL, LINS, COLS.
- **Texto:** CONCAT, CONCATENAR, UNIRTEXTO, ESQUERDA, DIREITA, EXT.TEXTO,
  NÚM.CARACT, LOCALIZAR, PROCURAR, SUBSTITUIR, MUDAR, MAIÚSCULA,
  MINÚSCULA, PRI.MAIÚSCULA, ARRUMAR, TEXTO, VALOR, REPT, EXATO, CARACT,
  CÓDIGO.
- **Data e hora:** HOJE, AGORA, DATA, DIA, MÊS, ANO, HORA, MINUTO,
  SEGUNDO, DIA.DA.SEMANA, NÚMSEMANA, DATAM, FIMMÊS, DIATRABALHOTOTAL,
  DIATRABALHO, DATADIF, DATA.VALOR, TEMPO.
- **Informação:** ÉCÉL.VAZIA, ÉERRO, ÉERROS, ÉNÚM, ÉTEXTO, É.NÃO.DISP,
  ÉLÓGICO.
- **Financeiro:** PGTO, VP, VF, TAXA, NPER, VPL, TIR.

Nomes do Excel em português do Brasil; cada um tem o equivalente em
inglês gravado no arquivo. A tabela de tradução é conferida contra um
Excel pt-BR na etapa 2.

## Perguntas

- [x] **Motor:** próprio, em Rust, sem IronCalc (Ygor, 2026-11-29).
  Motivos no Design.
- [x] **Português nas fórmulas:** nativo, desde a primeira versão (R12).
- [x] **Avisar ou preservar:** preservar tudo (R9), viável com o motor
  próprio (protótipo de 2026-11-29).
- [x] **Onde abre:** janela própria por planilha (Ygor, 2026-11-29).
- [x] **Funções:** o máximo possível igual ao Excel; o anexo A é a
  primeira leva (Ygor, 2026-11-29; R13).
- [x] **Matrizes dinâmicas:** na etapa seguinte (Ygor, 2026-11-29).
- [x] **CSV:** sim, abrir e salvar (Ygor, 2026-11-29; R25, R26).
- [x] **"Abrir com":** sim, já nesta versão (Ygor, 2026-11-29; R27, R28).
- [x] **Propósito do produto:** o Papeo passa a ser uma suíte;
  `arquitetura.md` §1 atualizada (Ygor, 2026-11-29).

## Design

Base: dois testes de 2026-11-29 (Windows, release com LTO, dados
sintéticos): o IronCalc 0.9.1 e um protótipo do motor próprio (etapa 1,
arquivo sem perdas).

| | IronCalc 0.9.1 | Protótipo próprio |
|---|---:|---:|
| Abrir 100 mil linhas (1 milhão de células) | 1,41 s | 0,54 s |
| Editar 1 célula | 117 ms (recalcula tudo) | — (etapa 2: incremental) |
| Salvar 100 mil linhas | 1,09 s | 0,72 s |
| Binário | +6,2 MB | +0,55 MB |
| Gráficos, imagens, notas, validação, filtro ao salvar | perdidos | iguais byte a byte |
| Português | não tem | nativo (R12) |
| Memória, 1 milhão de células | +64 MB | +111 MB (estrutura ingênua; meta R19) |

O protótipo copia sem recomprimir toda parte do zip que não mudou (16 de
18 no arquivo de teste) e, nas abas editadas, recorta só as células
alteradas: as demais saem byte a byte iguais. O IronCalc abriu o arquivo
gravado e recalculou certo.

- **Módulos:** crate novo `crates/papeo-office/` (Rust puro, sem Tauri;
  testável com `cargo test -p papeo-office`):
  - `xlsx/`: pacote (zip, `[Content_Types]`, rels), leitura das abas e
    textos compartilhados, gravação por recorte (R9), limite descompactado
    (R22), `fullCalcOnLoad` e remoção do `calcChain.xml` quando houver
    fórmula sem valor.
  - `grid/`: células em colunas compactas (valor `f64` ou índice de
    texto, estilo `u16`, fórmula como índice numa tabela de fórmulas
    compartilhadas) para cumprir R19.
  - `formula/`: analisador em inglês (arquivo) e português (tela) (R12),
    árvore da fórmula, referências, deslocamento em inserir/excluir
    (R10), expansão de fórmulas compartilhadas do Excel (`t="shared"`).
  - `calc/`: grafo de dependências e recálculo incremental (R17), funções
    do anexo A (R13), valor gravado para funções desconhecidas (R14),
    funções voláteis.
  - `numfmt/`: códigos de formato de número e datas do Excel (R4), com
    separadores conforme o idioma.
  - `src-tauri/src/sheets.rs`: janelas `sheet-<n>`, registro dos
    documentos abertos com lock próprio (fora do `AppState`), abrir,
    salvar e recalcular em thread de trabalho (R16), liberação ao fechar
    (R20), pergunta de mudanças não salvas (R15).
  - Interface: raiz `Sheet.svelte` (`__PAPEO_VIEW = 'sheet'`), grade
    desenhada em `<canvas>` (só a área visível; R18), editor de célula e
    barra de fórmula em HTML por cima, barra de ferramentas de R4/R5.
  - `attachment.rs`, `AttachmentBar.svelte` e o leitor de e-mail ganham
    "Editar no Papeo" para `.xlsx` (R2).
  - `papeo-office::csv`: leitura com detecção de separador e codificação,
    gravação da aba ativa (R25, R26). Ao salvar como CSV, o documento
    continua `.xlsx` na memória até a pessoa fechar.
  - "Abrir com" (R27, R28): no Windows, ganchos do instalador NSIS
    (`src-tauri/nsis/hooks.nsh`) registram o ProgID `Papeo.xlsx`/
    `Papeo.csv`, a entrada em `OpenWithProgids` e
    `Applications\papeo.exe` (o `bundle.fileAssociations` do Tauri não
    serve: ele troca o padrão da extensão); o desinstalador remove só
    isso. No macOS, `CFBundleDocumentTypes` no `Info.plist`, papel Editor
    e rank Alternate. Windows: `tauri-plugin-single-instance` passa os
    argumentos da segunda execução para a instância aberta (sem arquivo,
    mostra a janela principal); arquivo na linha de comando da primeira
    abre no `RunEvent::Ready`. macOS: `RunEvent::Opened`. Um arquivo
    pedido durante o bloqueio espera numa lista (`sheets.rs`) e abre no
    desbloqueio; o erro ao abrir vai num diálogo do sistema.
- **Correção (R13):** cada `.xlsx` salvo pelo Excel guarda o valor que o
  Excel calculou para cada fórmula. O teste abre um acervo desses
  arquivos, recalcula com o motor e compara célula a célula; a cobertura
  é medida função por função. Os arquivos do acervo são sintéticos (sem
  dados pessoais) e gerados num Excel de verdade.
- **Dependências:** `zip` e `quick-xml`, nas versões que já estão no
  `Cargo.lock`; o `zip` passa a ligar `deflate-flate2-zlib-rs` (Rust
  puro). Nenhum motor de planilha de terceiros. Nova:
  `tauri-plugin-single-instance` (R28). Para CSV em Windows-1252, a
  conversão é uma tabela de 128 caracteres no próprio crate.
- **Dados persistidos:** `recent-docs.json` na pasta de configuração
  (R30, R31): lista `{path, at}` (caminho absoluto, segundos Unix), no
  máximo 20, gravada inteira por troca atômica (`write_atomic`). Arquivo
  ilegível vira lista vazia (aceito: a lista é só conveniência);
  "Esqueci o PIN" a apaga. Nada em `services.json`; `settings` só ganha
  o id de cartão `docs` em `HOME_CARDS` (spec 34).
- **Documentos (R29–R31):** `src-tauri/src/docs.rs` guarda a lista com
  lock próprio e avisa a interface pelo evento `papeo://docs`; comandos
  `docs_recent`, `docs_forget`, `docs_clear` e `docs_reveal` (este só para
  caminhos que estão na lista) na capability `default`. Abrir um recente
  usa `sheet_open(path)`. Interface: `Documents.svelte` (página
  `documents`) e o cartão `docs` do Início. Desde 2026-12-08 a tela
  tem dois grupos, "Criar" (planilha, documento) e "Abrir": "Abrir do
  computador…" (`docs_open`, um diálogo para `.xlsx`, `.csv`, `.docx` e
  `.pdf`, que escolhe o editor pela extensão como no soltar), "Abrir do
  Nextcloud" (leva à tela Arquivos, spec 51 R2) e "Juntar PDFs…"; a dica
  de arrastar virou uma área tracejada. Os "Abrir planilha/documento/PDF…"
  separados continuam na paleta de comandos.
- **Soltar arquivo na tela Documentos:** a interface (`ui`) não tem o
  soltar nativo (no Windows ele desligaria o arrastar do HTML). Enquanto a
  tela está aberta sem conta, o backend põe por cima da área de conteúdo
  uma webview local `docs-<n>` (capability `docs`: só `docs_*`,
  `sheet_new`, `sheet_open`) com a mesma página e o soltar nativo; soltar
  `.xlsx` abre a planilha ligada ao arquivo. A camada segue o tema da
  interface (`docs_view(open, theme)`), aparece só depois de montar
  (`docs_ready`), some com diálogo, conta aberta ou bloqueio
  (`apply_layout`) e é fechada ao sair da tela.
- **Comandos e permissões:** a janela principal (capability `default`)
  ganha `sheet_new` e `sheet_open` (diálogo ou caminho). As janelas
  `sheet-*` (capability nova `sheets`, só com os comandos `sheet_*` e
  `core:event:default`) usam `sheet_meta`, `sheet_view`, `sheet_input`,
  `sheet_set`, `sheet_clear`, `sheet_format`, `sheet_warnings`,
  `sheet_structure`, `sheet_col_width`, `sheet_row_height`,
  `sheet_freeze`, `sheet_merge`, `sheet_unmerge`, `sheet_add_tab`,
  `sheet_rename_tab`, `sheet_move_tab`, `sheet_delete_tab`, `sheet_undo`,
  `sheet_redo`, `sheet_copy`, `sheet_paste`, `sheet_save`,
  `sheet_save_as`, `sheet_close` e `sheet_cancel_close`. Linhas, colunas
  e abas contam a partir de 0 na interface; a conversão para a contagem
  do Excel (a partir de 1) fica só em `sheets.rs`. O documento é sempre o da janela que
  chama (rótulo da webview); nenhum comando recebe caminho vindo dela.
  Erros voltam como código (`blocked.table`, `badFormula:5`, `locked`…)
  que a interface traduz. Contrato em `src/lib/api.ts` (`sheetApi`).
  Nunca na capability `services` (sites remotos).
- **Documento aberto (etapa 5):** o `Workbook` usa `Rc` e não passa entre
  threads; cada documento tem a própria thread (pilha de 8 MB) que o
  possui e executa as tarefas dos comandos em ordem, por canal. O registro
  `rótulo → canal` fica num `Mutex` próprio, nunca junto do
  `AppState::lock()`. A thread termina quando a janela é destruída (R20).
  Abrir lê e valida o arquivo na thread nova antes de criar a janela; erro
  volta ao chamador e nada abre (R22). Enquanto abre, a janela principal
  mostra o andamento (indeterminado; R16).
- **Desfazer (R6):** histórico de ações da sessão com cursor. Digitar,
  limpar e colar valores guardam o conteúdo anterior das células e
  desfazem na hora; as demais ações (formatos, estrutura, abas, colar com
  formatos) desfazem reabrindo a última versão gravada e refazendo as
  ações até o ponto pedido. Uma base nova é montada na memória a cada 200
  ações; acima de 1000 ações, as mais antigas saem. "Modificado" é o
  cursor diferente do ponto da última gravação.
- **Área de transferência (R7):** a interface usa os eventos
  `copy`/`paste` do navegador (sem ler a área de transferência por
  conta própria). Copiar devolve o texto mostrado separado por tabulação
  (com aspas como o Excel quando há tabulação ou quebra) e um tipo
  próprio com fórmulas na forma do arquivo, valores e formatos; colar do
  Papeo desloca as referências relativas; colar texto interpreta cada
  campo como se fosse digitado. Limitação: lógicos e erros escritos como
  valor (não fórmula) colam como o texto mostrado.
- **Salvar (R8):** grava num temporário ao lado e renomeia por cima; planilha
  nova pede o local (diálogo nativo, pasta de downloads). Só `.xlsx`
  nesta etapa.
- **Fechar e sair (R15):** fechar a janela com mudanças cancela o
  fechamento e pede à interface o diálogo Salvar/Descartar/Cancelar
  (evento `sheet-ask-close`). Sair pela bandeja, fechar a janela
  principal sem "manter na bandeja" ou ⌘Q fecha as planilhas sem mudanças
  e pergunta nas demais, uma por vez; o app sai quando a última fecha.
  Cancelar (ou salvar cancelado) interrompe a saída
  (`sheet_cancel_close`). Fechar sempre passa pela interface, que conclui
  a edição aberta na célula antes de decidir. Com o app bloqueado, sair
  com planilhas modificadas só mostra a tela de desbloqueio. Instalar
  atualização é recusado enquanto houver planilha modificada.
- **Bloqueio (R23):** bloquear esconde as janelas de planilha (como as
  contas separadas) e as mostra de novo ao desbloquear; abrir e criar são
  recusados. A janela de planilha em uso conta como uso do Papeo para o
  bloqueio automático.
- **Concorrência:** abrir e salvar fora da thread principal. Criar a
  janela sem segurar o registro dos documentos nem o `AppState::lock()`.
- **Segurança e privacidade:** só caminhos escolhidos pela pessoa (diálogo,
  arrastar) ou o temporário do anexo (spec 21). Macros e links externos
  nunca executados nem seguidos (R21). Cópia salva de anexo marcada como
  vinda da internet (spec 06 R2). Limite de 500 MB descompactado contra
  zip-bomba (R22). XML lido sem DTD nem entidades externas.
- **Plataformas:** iguais. No Mac, o Quick Look continua para só ver; no
  Windows, "Editar no Papeo" também resolve a falta de visualização do
  Office (spec 21).

## Tarefas

Cada etapa sai pronta e testável.

1. [x] Respostas das perguntas; `arquitetura.md` §1 atualizada. As §4 e
   §12 acompanham o código de cada etapa.
2. [x] **Etapa 1 — arquivo sem perdas:** `papeo-office` (`package`,
   `read`, `grid`, `write`, `workbook`) (R9, R19, R22) — testes em
   `crates/papeo-office/tests/xlsx.rs`: partes e células não editadas
   iguais byte a byte (gráfico, desenho, nota, validação, filtro, mescla,
   formatação condicional), fórmula compartilhada protegida, prefixo de
   namespace, células sem `r`, arquivos inválidos e memória por célula;
   abas fora de ordem ou truncadas recusam gravar em vez de perder edição;
   limites de conteúdo do Excel.
3. [x] **Etapa 2 — fórmulas:** analisador pt/en, grafo e recálculo
   incremental, funções do anexo A e mais (cerca de 200) (R3, R12, R13,
   R14, R17) — testes de unidade por família (casos de referência do
   Excel), recálculo em `tests/xlsx.rs`, tempos em release. Pendente: o
   acervo de arquivos gerados num Excel de verdade, comparado célula a
   célula, e a conferência dos nomes em português num Excel pt-BR.
4. [x] **Etapa 3 — formatos de número, datas e estilos** (R4), no crate:
   - `numfmt.rs`: interpreta o código de formato do Excel (seções,
     condições, cores, literais, `0 # ?`, milhar, escala, `%`, científico,
     frações, datas e horas, tempo decorrido `[h]`, moeda `[$R$-416]`,
     "Geral") e devolve o texto da célula no idioma; formatos internos
     0–49 (o 14 segue o idioma); TEXTO usa o mesmo interpretador.
   - `styles.rs`: lê `styles.xml` (formatos de número, fontes, preenchimentos,
     `cellXfs`, alinhamento, quebra; cores RGB, indexadas e de tema com
     `tint`) e expõe o estilo de cada célula; `Workbook::set_format` muda
     negrito, itálico, sublinhado, cores, alinhamento, quebra e formato de
     número reaproveitando ou acrescentando `xf`, fonte, preenchimento e
     `numFmt`; a gravação acrescenta ao `styles.xml` sem mexer no que já
     existe e troca só o `s` das células afetadas.
   — testes: formatos de referência do Excel em en e pt-BR; estilo
   acrescentado e relido; partes e células não tocadas iguais byte a byte.
   Feito: `set_format` limitado a 65.536 células por vez (linha/coluna
   inteira fica para os formatos de linha e coluna); `styles.xml` ilegível
   abre sem formatos e não é regravado; TEXTO com código que o interpretador
   não entende, ou negativo em formato com condições, fica não calculado
   (R14). Pendente: conferir num Excel pt-BR os nomes de cor e a letra do
   ano, e o sinal em formatos com condições.
5. [x] **Etapa 4 — estrutura:** inserir/excluir com ajuste de referências
   e aviso (R5, R10, R11), no crate:
   - `formula/adjust.rs`: ajuste de uma fórmula a inserir/excluir linhas ou
     colunas numa aba (como o Excel: depois do ponto desloca, intervalo que
     atravessa cresce ou encolhe, alvo todo excluído vira `#REF!`), a
     renomear aba e a excluir aba (`#REF!`). Fórmula que não muda sai com o
     texto original; fórmula que o motor não entende não é tocada e gera
     aviso (R11).
   - `Workbook::insert_rows`, `delete_rows`, `insert_cols`, `delete_cols`:
     grade, edições e fórmulas de todas as abas em memória; recálculo total
     depois. `structure_warnings` lista antes o que não será ajustado
     (tabela dinâmica, segmentação, minigráficos e outras extensões
     `x14`, comentários encadeados, ordenação/quebras/intervalos protegidos,
     fórmulas não entendidas, links externos) para o app oferecer
     Cancelar/Continuar — também antes de renomear ou excluir a aba. Excluir parte de uma fórmula de
     matriz é recusado (como no Excel).
   - Gravação: as operações estruturais são reaplicadas, em ordem, ao XML
     original antes do recorte das edições: linhas e células (`r`),
     `<f>` (compartilhadas que tocam a aba alterada viram fórmulas comuns),
     `dimension`, `cols`, mesclas, formatação condicional e validação
     (`sqref` e fórmulas), `autoFilter`, hyperlinks, nomes definidos,
     comentários (`ref`), séries de gráfico (`c:f`), âncoras de desenho
     (`xdr:from`/`xdr:to`) e `ref` de tabelas (só linhas; colunas que
     atravessam tabela são recusadas). Abas não afetadas saem iguais.
   - Abas: `add_sheet`, `rename_sheet` (fórmulas e nomes acompanham),
     `move_sheet`, `delete_sheet` (referências viram `#REF!`; recusa a última
     aba). Partes: `workbook.xml` (abas, `localSheetId`, `activeTab`),
     relações e `[Content_Types].xml`; `docProps/app.xml` não é tocado (o
     Excel não o confere).
   - Também: largura de coluna, altura de linha, congelar painéis, mesclar e
     desfazer mescla.
   — testes: tabela de casos de ajuste do Excel; arquivo com mescla,
   validação, condicional, nome, gráfico e comentário ajustados e relidos;
   abas não tocadas iguais byte a byte.
6. [x] **Etapa 5 — app:** `sheets.rs`, capability `sheets`, comandos,
   `Sheet.svelte` com grade em canvas, desfazer, área de transferência,
   salvar (R1, R2, R6, R7, R8, R15, R16, R18, R20, R23).
7. [x] **Documentos e recentes** (R29–R31): item da barra lateral, tela
   Documentos, lista de recentes e cartão do Início.
8. [x] **"Editar no Papeo" nos anexos (R2), segurança (R21) e idioma
   (R24):** a janela de anexos ganha "Editar no Papeo" para `.xlsx`
   (`attachment_edit`, capability `attachment`): o arquivo temporário é
   lido e aberto como planilha sem caminho (a primeira gravação pede o
   local, padrão Downloads) e a visualização fecha. A cópia gravada de um
   anexo recebe a marca de arquivo vindo da internet (`mark_downloaded`,
   spec 06 R2) e entra nos recentes. Do leitor de e-mail, o caminho é a
   visualização do anexo. R21: a janela de planilha só carrega a
   interface local, a grade não segue links, o crate não busca vínculos
   externos nem executa macros (ficam no arquivo, intactos). R24: trocar o
   idioma relê títulos e textos das janelas de planilha e a grade volta a
   pedir os valores na forma do idioma novo. Limitação: a cópia salva,
   reaberta pelos recentes, perde a marca de internet na próxima
   gravação (a sessão nova não sabe a origem).
9. [x] **CSV (R25, R26):** `papeo-office::csv` (`csv_to_xlsx`,
   `Workbook::to_csv`); abrir `.csv` pelo diálogo, soltar e recentes;
   "Salvar" num `.csv` e "Salvar como" com filtro CSV gravam a aba ativa
   depois do aviso (`csvConfirm`). Anexo `.csv` ainda não tem "Editar no
   Papeo" (fica para depois). Hora junto da data (`29/11/2026 10:30`) e
   lógicos (`VERDADEIRO`) ficam texto.
10. [x] **"Abrir com" e instância única (R27, R28):** ganchos NSIS,
   `CFBundleDocumentTypes`, `tauri-plugin-single-instance` (fora do
   autoteste, para não entregar a um Papeo de verdade aberto),
   `sheets::open_requested` com espera no bloqueio. Autoteste
   (`open_with_case`): pedido abre, repetido não duplica, bloqueado espera
   e abre no desbloqueio. App fechado (argumento no início) e a segunda
   execução real ficam para a conferência manual.
11. [x] Autoteste e conferência manual em macOS e Windows, incluindo abrir
    no Excel o arquivo salvo pelo Papeo.
    Feito no Windows: autoteste com `editor_case` (editar e salvar `.xlsx`
    pela capability `sheets`, CSV só depois da confirmação, bloqueio
    esconde a janela) e `open_with_case`, passando localmente; conferência
    manual do Ygor (2026-11-29). macOS: gates, clippy e autoteste
    completo passando no MacBook (2026-11-29, HEAD 5e6e34a; a feature
    `selftest` liga `tauri/custom-protocol` para usar o `dist`), e
    `CFBundleDocumentTypes` conferido no `.app`. Conferência manual do
    Ygor no macOS com o pacote da branch (número 0.19.0 no pacote; código da 0.20.0) (2026-11-29): feita.
    Revisão final da branch: "Esqueci o PIN" passou a fechar as planilhas
    abertas de anexos (`sheets::close_attachments`), e um anexo que
    termina de abrir com o app bloqueado é descartado, como no PDF.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R9 | `edits_keep_everything_else_byte_for_byte`, `save_without_edits_returns_the_same_bytes` (crate); falta abrir no Excel | ok | ok |
| R19 | `memory_per_cell_stays_under_40_bytes`; release com 1 milhão de células: modelo 28,7 MB, processo +32 MB (2026-11-29) | ok | ok |
| R22 | `rejects_bad_files` (não-zip, cifrado, limite, XML quebrado), `lying_zip_header_does_not_pass_the_real_limit`, `two_sheets_on_the_same_part_are_rejected`; mensagem ao usuário só na etapa 5 | ok | ok |
| R16 | release: 100 mil linhas × 10 colunas abrem em 0,60 s (crate; falta a interface) | ok | ok |
| R3 | `edits_recalculate_dependents_and_save_their_values`, `shared_formula_children_recalculate_and_keep_their_xml`, `names_other_sheets_and_whole_columns`, `circular_references_show_zero` (crate; falta a interface) | ok | ok |
| R12 | `formula::tests::portuguese_form`, `parses_and_prints_back`; nomes pt-BR ainda não conferidos num Excel pt-BR | ok | ok |
| R13 | testes por família em `formula/functions/*.rs` com valores de referência do Excel; falta o acervo de arquivos do Excel | ok | ok |
| R14 | `unknown_function_keeps_the_stored_value`, `try_eval` → `None` (função desconhecida, nome, resultado matricial) | ok | ok |
| R4 | `numfmt::tests` (en e pt-BR, internos, datas 1900/1904), `styles::tests`, `format_changes_append_styles_and_keep_the_rest`, `format_limits_and_files_without_styles`, `unreadable_styles_still_open_and_save_untouched` (crate; falta a interface e abrir no Excel) | ok | ok |
| R5, R10, R11 | `deleting_a_row_adjusts_everything_that_points_to_it`, `inserting_columns_shifts_and_grows_ranges`, `structure_refusals`, `drawings_tables_and_note_shapes_follow_rows`, `sheets_add_rename_move_delete`, `widths_heights_freeze_and_merges_round_trip`, `review_regressions_stage4`, `renaming_or_deleting_a_sheet_keeps_array_formulas`; `formula::adjust` (18). Release, 200 mil fórmulas compartilhadas: inserir linha no meio 0,5 s (crate; falta a interface e abrir no Excel) | ok | ok |
| R17 | release, 100 mil linhas e 200 mil fórmulas: editar célula com 10 001 dependentes 8,9 ms (mediana; pior 11,0 ms), com 1 dependente 47 µs (2026-11-29) | ok | ok |
| R1, R2, R6, R7, R8, R15, R18, R20, R23 | `sheets::tests` (desfazer rápido e por reconstrução, ponto da gravação, colar que falha, histórico longo, texto com tabulação, formatos da tela), `ui::tests::inputs_round_trip_and_formulas_shift`, `tests/capabilities.test.mjs` (`sheetApi` na capability `sheets`); interface exercitada no navegador com o modelo de teste (`pnpm dev`, `#sheet`): digitar, fórmula, erro de fórmula, formatos, desfazer, inserir linha com avisos, abas, rolagem até a linha 100 000, copiar, pergunta ao fechar. Conferido pelo Ygor no Windows (2026-11-29): salvar e abrir no Excel, copiar/colar com o Excel, desfazer, fechar/sair com pergunta, soltar arquivo, bloqueio com planilha aberta. Falta macOS (WKWebView) | ok | ok |
| R27, R28 | `path_tests::files_from_the_command_line`; autoteste `open_with_case` (Windows, local); conferido pelo Ygor no Windows com o instalador (2026-11-29): Papeo no "Abrir com" com o padrão intocado, abrir com o app fechado, aberto e bloqueado, mesmo arquivo sem duplicar, erro em diálogo. Falta: desinstalar remove a entrada; macOS | ok | ok |
| R25, R26 | `csv::tests` (separadores, `sep=`, empate `;`/`,`, UTF-8/BOM, UTF-16, Windows-1252, aspas e quebras, números/%/datas em pt e en, textos preservados, controles, gravação pt/en e reabrir), `path_tests::csv_files_and_sheet_names`; release, 100 mil linhas × 10 colunas (4 MB): converter 1,1 s, abrir 0,75 s, gravar 1,3 s. Conferido pelo Ygor no Windows (2026-11-29): abrir, salvar com o aviso, salvar como CSV, trocar de aba, abrir no Excel. Falta macOS | ok | ok |
| R21 | código: `papeo-office` sem dependência de rede; a capability `sheets` só tem os comandos do editor (sem `http`/`shell`); abre só `.xlsx` e `.csv` (sem macros); vínculos externos (`REL_EXTERNAL`) e partes desconhecidas são guardados sem seguir, e a tela mostra os valores salvos | ok | ok |
| R8 (revisão 2026-12) | código: `Session::mtime` conferido no `save_impl` (`changedOnDisk`, repetir com `force`), nome completado que existe dá `exists`, bloqueio conferido depois do diálogo, `OPENING` contra duas janelas do mesmo arquivo; interface pergunta "Sobrescrever o arquivo?" | ok | — |
| R24 | `tests/i18n.test.mjs` (catálogo en completo, interface e Rust); troca de idioma relê as janelas de planilha (etapa 8) | ok | ok |

Conferência final do Ygor (2026-11-29), Windows e macOS com os pacotes da branch (número 0.19.0 no pacote; código da 0.20.0): todos os testes manuais da spec, inclusive abrir no Excel o arquivo salvo, nomes de função num Excel pt-BR, desinstalar removendo o "Abrir com" e a interface com 100 mil linhas (R16 aprovado).
