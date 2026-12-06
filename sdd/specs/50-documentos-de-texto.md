# 50 — Documentos de texto (.docx)

- **Estado:** implementada (aprovada por Ygor, 2026-12-06; conferência no Word, no Mac e no app nativo pendente)
- **Versão:** 0.25.0
- **Relacionadas:** 05, 06, 20, 21, 34, 35, 36

## Problema

Documentos do Word chegam por e-mail e mensageiro tanto quanto planilhas,
e o Papeo só sabe guardá-los em Downloads; no Windows nem mostra o
conteúdo (spec 21). Para corrigir uma palavra ou preencher um modelo é
preciso abrir o Word, pesado e pago, ou subir o arquivo para um site. A
spec 35 deixou os `.docx` para uma especificação própria: este é o
segundo passo da suíte.

## Fora do escopo

- `.doc` (binário antigo), `.odt`, `.rtf`, `.pages` e arquivos com senha.
- `.docm`, `.dotm` e macros: nunca executadas; esses formatos são
  recusados (R20).
- Editar cabeçalho e rodapé, notas de rodapé e de fim, caixas de texto,
  formas, SmartArt, gráficos, equações, objetos incorporados, campos
  (sumário, número de página, referência cruzada), seções e colunas: o
  que já existe aparece e é preservado (R11, R12).
- Controle de alterações: registrar, aceitar ou rejeitar (R13).
- Comentários: criar, responder ou resolver (os existentes aparecem).
- Tela paginada igual à do Word, régua e margens arrastáveis. A tela é em
  fluxo contínuo; páginas só no PDF e na impressão (R18).
- Coautoria, sincronização, mala direta.
- Fontes embutidas no `.docx` (o Papeo usa a fonte do sistema com o
  mesmo nome ou uma parecida).
- Converter PDF em Word.

## Requisitos

### Abrir e criar

- **R1.** Quando a pessoa escolher "Novo documento" (tela Documentos ou
  paleta de comandos), o Papeo deve abrir o editor com um documento vazio
  em A4, margens de 2,5 cm, estilo Normal e os estilos de título do Word.
- **R2.** Quando a pessoa abrir um `.docx` pelo botão Abrir da tela
  Documentos, arrastando o arquivo para ela, pelos recentes, por "Abrir
  com" do sistema ou por "Editar no Papeo" num anexo, o Papeo deve
  mostrá-lo numa janela de documento própria.
- **R3.** O Papeo deve mostrar o documento com a formatação do arquivo:
  estilos (com herança do padrão do documento e do estilo base), fonte,
  tamanho, negrito, itálico, sublinhado, tachado, cor, realce,
  sobrescrito e subscrito, alinhamento, recuos, espaçamento entre linhas
  e parágrafos, listas com a numeração calculada como no Word, tabelas
  (células mescladas, bordas, sombreamento, largura), imagens no texto,
  links, quebras de página e de seção (como uma linha marcada),
  cabeçalho e rodapé da primeira seção (acima e abaixo do texto,
  esmaecidos), notas de rodapé no fim e comentários na margem.

### Editar

- **R4.** O editor deve aceitar digitar, apagar, selecionar (inclusive
  entre parágrafos), Enter (parágrafo novo com o estilo do anterior, ou o
  "estilo seguinte" do título), Shift+Enter (quebra de linha), Tab e
  acentos digitados por tecla morta ou método de entrada.
- **R5.** O editor deve oferecer para o trecho selecionado: fonte (lista
  das fontes do sistema), tamanho, negrito, itálico, sublinhado,
  tachado, cor, realce, sobrescrito, subscrito e limpar formatação.
  `Ctrl+B/I/U` (⌘ no Mac).
- **R6.** O editor deve oferecer para o parágrafo: estilos do documento
  (Normal, Título 1–3, Citação e os demais que o arquivo tiver),
  alinhamento (esquerda, centro, direita, justificado), aumentar e
  diminuir recuo, espaçamento entre linhas, lista com marcadores, lista
  numerada (criar, continuar, subir e descer de nível) e inserir quebra
  de página.
- **R7.** O editor deve permitir editar o texto dentro das tabelas,
  inserir uma tabela (linhas × colunas), inserir e excluir linhas e
  colunas e excluir a tabela.
- **R8.** Se a inserção ou exclusão de linha ou coluna atravessar uma
  célula mesclada, então o Papeo deve recusar dizendo o motivo, sem mudar
  a tabela.
- **R9.** O editor deve permitir inserir imagem PNG, JPEG ou GIF do disco
  (no texto, com largura limitada à da página), redimensionar mantendo a
  proporção e excluir. Imagens flutuantes que já existem aparecem junto
  do parágrafo em que estão ancoradas e são preservadas.
- **R10.** O editor deve ter desfazer e refazer (`Ctrl+Z`, `Ctrl+Y`; ⌘ no
  Mac) para toda edição da sessão, e localizar e substituir (`Ctrl+F`,
  `Ctrl+H`) com "diferenciar maiúsculas" e "palavra inteira".

### Arquivo sem perdas

- **R11.** Ao salvar, o Papeo deve manter intacto tudo o que a pessoa não
  editou: partes do pacote, estilos, numerações, cabeçalhos, rodapés,
  notas, comentários, propriedades, imagens e os próprios parágrafos e
  tabelas não editados saem byte a byte iguais. Num parágrafo editado,
  marcadores, âncoras de comentário, campos e controles de conteúdo
  continuam no mesmo ponto do texto, e os trechos não reformatados mantêm
  a formatação original.
- **R12.** Se o documento tiver conteúdo que o Papeo não edita (caixa de
  texto, forma, gráfico, SmartArt, equação, objeto incorporado, campo,
  controle de conteúdo, HTML incorporado), então o Papeo deve mostrá-lo
  pelo último resultado gravado no arquivo (ou por um bloco com o nome do
  tipo, quando não houver) e travado: não dá para editar por dentro; dá
  para apagá-lo inteiro, com desfazer.
- **R13.** Se o documento tiver alterações controladas, então o Papeo deve
  mostrá-las (inserido sublinhado, excluído tachado, na cor do autor) e
  travar os parágrafos que as contêm, sugerindo aceitá-las ou rejeitá-las
  no Word. Se o documento estiver com "controlar alterações" ligado,
  então o Papeo deve avisar ao abrir que as edições feitas nele não serão
  marcadas.
- **R14.** O arquivo gravado pelo Papeo deve abrir no Word (Windows e Mac)
  sem aviso de reparo e com as edições aparecendo como no Papeo.

### Salvar e fechar

- **R15.** Salvar (`Ctrl+S`) deve gravar no mesmo arquivo; "Salvar como"
  deve pedir outro nome. Documento novo ou vindo de anexo sempre pede o
  local na primeira gravação (padrão: Downloads). Gravação por temporário
  e troca; cópia de anexo marcada como vinda da internet (spec 06 R2).
  Nome escolhido sem a extensão ganha `.docx` (ou `.pdf` ao exportar); se
  o nome com a extensão já existe, o Papeo recusa e pede outro, em vez de
  sobrescrever um arquivo que o diálogo não confirmou.
- **R16.** Se a pessoa fechar o documento ou sair do Papeo com mudanças
  não salvas, então o Papeo deve perguntar: Salvar, Descartar ou
  Cancelar (como na spec 35 R15).
- **R17.** Se o arquivo mudar no disco enquanto está aberto, então salvar
  deve avisar e oferecer sobrescrever ou "Salvar como".

### PDF e impressão

- **R18.** "Exportar PDF…" deve gravar um PDF paginado com o tamanho de
  página, as margens, o cabeçalho e o rodapé de cada seção, imagens e
  tabelas, e "Imprimir" (`Ctrl+P`) deve usar o mesmo resultado. O mesmo
  documento com as mesmas fontes deve dar o mesmo PDF no Windows e no
  Mac. As quebras de página podem diferir das do Word; quebras de página
  explícitas são respeitadas. Depois de exportar, o Papeo oferece abrir o
  PDF no leitor (spec 36). Links para marcadores do documento levam à
  página do marcador no PDF.

### Anexos, recentes e sistema

- **R19.** Na janela de anexos (spec 21), um `.docx` deve ter "Editar no
  Papeo", que abre o documento sem caminho (R15). No Windows, onde não há
  visualização do Office, abrir o anexo para ver deve mostrar o documento
  na janela de documento em modo leitura, com "Editar", "Salvar nos
  downloads" e "Abrir no app"; no Mac, o Quick Look continua.
- **R20.** Se o arquivo estiver corrompido, protegido por senha, for
  `.doc`, `.docm` ou `.dotm`, não for `.docx` ou passar do limite
  descompactado (500 MB), então o Papeo deve dizer o motivo (no `.doc`:
  "formato antigo do Word; salve como .docx no Word") e não deve alterar o
  arquivo.
- **R21.** O editor não deve acessar a rede, executar macros nem buscar
  imagens ou partes vinculadas fora do arquivo (aparecem como bloco
  "imagem vinculada"); links só abrem com `Ctrl`+clique (⌘ no Mac) e só
  `http`, `https` e `mailto`, pelo navegador do sistema. Link para um
  marcador do próprio documento (`w:anchor`) não sai do Papeo: o mesmo
  `Ctrl`+clique rola a tela até o marcador.
- **R22.** Abrir e salvar um `.docx` do disco deve pô-lo nos recentes da
  tela Documentos (spec 35 R30, R31), com ícone de documento de texto.
- **R23.** Na instalação, o Papeo deve se registrar como app capaz de
  abrir `.docx` ("Abrir com"), sem tomar o lugar do programa padrão, e
  abrir o arquivo pedido pelo sistema como na spec 35 R28.
- **R24.** Enquanto o app estiver bloqueado (spec 05), as janelas de
  documento devem ficar cobertas e nenhum arquivo deve abrir.
- **R25.** Menus, avisos e diálogos do editor devem seguir o idioma do
  Papeo (spec 20); o corretor ortográfico do sistema sublinha erros no
  idioma do parágrafo (ou no do Papeo, se o parágrafo não disser), sem
  mandar texto para fora do computador.

### Desempenho e recursos

- **R26.** Na máquina de referência, um documento de 300 páginas de texto
  com 50 imagens deve abrir em até 1 s, e cada tecla digitada deve
  aparecer em até 16 ms, sem crescer com o tamanho do documento.
- **R27.** Enquanto nenhum documento estiver aberto, o Papeo não deve
  manter memória, janela nem tarefa do editor; fechar o último deve
  liberar tudo.
- **R28.** A barra de status deve mostrar a contagem de palavras (do
  documento e da seleção) e o zoom (50–200%). Enquanto a pessoa não escolher
  um zoom, o editor deve ajustá-lo à largura da janela quando ela for mais
  estreita que a folha (sem passar de 100%); Ctrl+0 volta a esse ajuste.
- **R29.** A barra de formatação deve mostrar o estilo, a fonte e o tamanho
  efetivos do texto no cursor (os do estilo quando não há formatação
  direta) e, sem cursor no texto, os do estilo Normal.

## Perguntas

- [x] **Nível de edição:** fiel com edição no lugar, sem perdas, fluxo
  contínuo na tela (Ygor, 2026-12-06).
- [x] **Primeira entrega:** abrir e editar, novo documento, tabelas e
  imagens, anexos do e-mail e exportar PDF (Ygor, 2026-12-06).
- [x] **Motor do PDF (R18):** motor de páginas próprio em Rust, em vez
  da impressão da webview (Ygor, 2026-12-06). Motivos: mesmo PDF no
  Windows e no Mac, testável na LXC e base para uma futura tela paginada.
  Custo aceito: etapa bem maior que a impressão da webview.
- [x] **Papel do documento novo:** A4 sempre, em qualquer idioma (Ygor,
  2026-12-06).

## Design

- **Módulos (crate):** `crates/papeo-office/src/docx/`, Rust puro,
  testável com `cargo test -p papeo-office`. Reaproveita `package.rs`
  (zip com limite, relações externas nunca seguidas) e `xml.rs`; erros
  novos `NotDocx`, `OldWord` e `MacroEnabled` ao lado de `Encrypted` e
  `Corrupt`.
  - Leitura: `mod.rs` (pacote, tema, `settings.xml`, seções, cabeçalhos,
    rodapés, notas, comentários), `styles.rs` (padrões, cadeia `basedOn`,
    estilos de tabela), `numbering.rs` (contadores por lista abstrata,
    reinícios e `lvlOverride`), `props.rs` (`pPr`/`rPr`/`sectPr` em
    camadas) e `body.rs` (blocos e itens em linha).
  - `model.rs`: blocos `Paragraph`, `Table` e `Kept`; parágrafo com
    trechos de texto formatados e itens em linha travados
    (`Inline::Kept`). Cada bloco e item guarda o intervalo de bytes no
    XML de origem (`src`) e cada bloco um id estável. Parágrafo que o
    intervalo não descreve com exatidão (campo que atravessa parágrafos
    ou contêineres, trecho que mistura `fldChar` com texto, revisão) fica
    travado (`Lock`) e é gravado como está.
  - `write.rs`: gravação por recorte, como o `write.rs` das planilhas:
    blocos não editados saem copiados do XML original; blocos editados
    são reescritos mantendo `pPr`/`rPr` originais quando a formatação não
    mudou e os itens travados no lugar. Filhos de `w:pPr`, `w:rPr`,
    `w:tblPr`, `w:tcPr` sempre na ordem do esquema (o Word acusa reparo
    com ordem errada; R14). Numerações novas e estilos usados pela
    primeira vez são acrescentados no fim de `numbering.xml`/`styles.xml`
    sem mexer nos existentes; imagens novas entram em `word/media/` com
    relação, `Default` no `[Content_Types].xml` e `wp:docPr/@id` único.
    As demais partes vão sem recomprimir.
  - `blank.rs`: documento vazio (R1) e os estilos embutidos (Normal,
    Title, Subtitle, Heading1–3, Quote, ListParagraph) acrescentados a um
    documento que não os tenha.
  - `edit.rs`: a edição que a interface manda. O documento aberto fica
    imutável na sessão (ids e intervalos estáveis); a edição é o corpo
    inteiro na ordem nova: `Keep(id)` (original byte a byte) ou bloco
    reescrito com `from` (o original de onde veio). Formatação de
    parágrafo e de trecho é a desejada (resolvida): só o que difere da
    referência (a do original, ou a herdada do estilo e da lista) vira
    formatação direta; `None` mantém a do original.
  - API: `Document::open(bytes)`, `body()` (modelo para a tela),
    `sections()` (R18), `Document::blank(lang)`,
    `save(&Edit) -> Vec<u8>` (validada: `Error::BadEdit` sem gravar),
    `image_info(bytes)` (PNG, JPEG, GIF pelo conteúdo).
- **Edição (R4–R10):** a interface é dona do modelo em edição e do
  desfazer. `Writer.svelte` (`__PAPEO_VIEW = 'writer'`) desenha os blocos
  em HTML num `contenteditable` controlado: `beforeinput` vira operação
  no modelo, a tela atualiza na hora (R26) e só os blocos alterados são
  redesenhados; composição de acentos segue `compositionstart/end`. A
  cada pausa (300 ms) e antes de salvar, fechar ou exportar, as mudanças
  vão ao backend como `writer_apply(changes)`. Itens travados são nós
  `contenteditable=false` com o id do original. Colar de fora entra como
  texto (nada de HTML externo; como na spec 31); dentro do Papeo, com a
  formatação (tipo próprio na área de transferência).
- **App:** `src-tauri/src/writer.rs`, janela `writer-<n>` por documento,
  registro com lock próprio (fora do `AppState`), abrir e salvar fora da
  thread principal; mesma pergunta ao fechar e sair, bloqueio, "Abrir
  com" em espera e liberação ao fechar que `sheets.rs` (o que for igual
  passa para um módulo comum na etapa do app, sem mudar o comportamento
  das planilhas). `docs.rs`: recentes aceitam `.docx`; `docs_open`
  decide planilha ou documento pela extensão.
- **Comandos e permissões:** capability `default` ganha `writer_new` e
  `writer_open`; capability `docs` (camada de soltar) também. Janelas
  `writer-*`, capability nova `writer` (só `writer_*` e
  `core:event:default`): `writer_meta`, `writer_doc` (o documento como
  foi aberto), `writer_image` (bytes de imagem do documento ou inserida),
  `writer_apply`, `writer_pick_image` (diálogo do sistema; PNG/JPEG/GIF
  até 20 MB), `writer_open_link`, `writer_save`, `writer_save_as`,
  `writer_close`, `writer_cancel_close`, `writer_edit` (sai do modo
  leitura, R19), `writer_save_download` e `writer_open_app` (anexo visto,
  R19); a etapa 4 acrescenta `writer_fonts` e a 5 `writer_export_pdf` e
  `writer_print`. O documento é sempre o da janela que chama; nenhum
  comando recebe caminho. Capability `attachment` ganha
  `attachment_writer` para `.docx`.
  Contrato em `src/lib/api.ts` (`writerApi`) e `devMock.ts`. Nunca na
  capability `services`. `build.rs` (`COMMANDS`) e `arquitetura.md` §12
  no mesmo commit.
- **Dados persistidos:** nenhum arquivo novo; `recent-docs.json` só passa
  a ter caminhos `.docx` (o formato `{path, at}` não muda; versões
  antigas ignoram a extensão desconhecida ao abrir — conferir).
- **PDF (R18):** motor de páginas próprio, `docx/layout/` no
  `papeo-office`, sem Tauri:
  - fontes: as do sistema achadas por nome (família, peso, itálico), com
    substituição por parecida e uma fonte de reserva; o crate recebe a
    lista de pastas de fontes do app, para os testes usarem fontes
    fixas;
  - forma das letras e kerning por um modelador (porte do HarfBuzz em
    Rust), quebra de linha pelo algoritmo Unicode (UAX 14) com hifenização
    desligada, texto bidirecional pelo `unicode-bidi` que já está no
    workspace;
  - paginação por seção (tamanho, margens, orientação, cabeçalho e rodapé
    da primeira página, pares e ímpares), parágrafos com "manter com o
    próximo", "manter linhas juntas" e controle de viúvas e órfãs, linhas
    de tabela sem quebra no meio quando couberem na página seguinte e
    cabeçalho de tabela repetido, imagens no texto, campos de número de
    página e total de páginas calculados (os demais campos pelo resultado
    gravado), travados pelo resultado gravado ou por um quadro com o nome
    do tipo;
  - gravação do PDF com fontes em subconjunto (`skrifa`/`subsetter`, já no
    workspace), texto selecionável e pesquisável, links clicáveis;
  - dependências novas (modelador, quebra de linha, busca de fontes do
    sistema) escolhidas na etapa 5 com versões compatíveis com o
    `read-fonts`/`skrifa` do `Cargo.lock`, para não duplicar crates de
    fontes; o motivo de cada uma vai no `Cargo.toml`.
  Imprimir abre esse PDF no leitor, só na memória, e a pessoa imprime de
  lá (a impressão do leitor, spec 36). Exportar roda fora da thread
  principal (os botões ficam desativados enquanto isso) e grava por
  temporário e troca; depois oferece abrir no leitor
  (`writer_open_export`, só o último PDF exportado pela janela).
  Testes na LXC: número de páginas, posição das quebras, cabeçalho e
  rodapé e texto extraído de volta pelo `papeo-pdf`, com fontes livres
  fixas nas fixtures.
- **"Abrir com" (R23):** ganchos NSIS ganham o ProgID `Papeo.docx`;
  `Info.plist` ganha o tipo `org.openxmlformats.wordprocessingml.document`,
  papel Editor, rank Alternate.
- **Concorrência:** documento `Send` (sem `Rc`), dentro de um `Mutex` por
  janela; abrir, aplicar, salvar e exportar fora da thread principal;
  criar a janela sem o lock do registro nem o `AppState::lock()`.
- **Segurança e privacidade:** XML sem DTD nem entidades externas; limite
  de 500 MB descompactado; relações `TargetMode="External"` nunca
  seguidas; `altChunk` e OLE nunca interpretados; HTML montado pela
  interface a partir do modelo (nada de HTML vindo do arquivo); a janela
  só carrega a interface local; imagens vão como `data:`/esquema próprio
  só para a própria webview. Corretor ortográfico do sistema (local).
- **Plataformas:** editor e PDF iguais; muda só onde ficam as fontes do
  sistema. No Windows, o modo leitura cobre a visualização de anexos
  (R19).

## Tarefas

Cada etapa sai pronta e testável. Fixtures sintéticas (sem dados
pessoais), geradas no Word e montadas no próprio teste.

1. [x] Respostas das perguntas; `arquitetura.md` §1 e §4.1.2 apontando a
   spec.
2. [x] **Etapa 1 — leitura (crate):** pacote, estilos com herança,
   numeração, tabelas, imagens, travados, alterações controladas (R3,
   R12, R13, R20, R21) — testes em `crates/papeo-office/tests/docx.rs`:
   modelo esperado por fixture, numeração igual à do Word, arquivos
   inválidos e `.doc`/`.docm`, vinculados não seguidos, tempo de R26.
   Feito em `crates/papeo-office/src/docx/`. Limitações conhecidas, para
   as etapas seguintes: estilos condicionais de tabela (primeira linha,
   faixas) não aplicados; propriedades liga/desliga somadas por
   sobreposição, não pelo "ou exclusivo" do Word entre estilo de
   parágrafo e de caractere; cor de tema (`themeColor`) usa o `val`
   gravado. A conferir num Word: lista que volta a um `numId` sem
   `startOverride` depois de outro `numId` da mesma abstrata com
   `startOverride` (o Papeo continua a contagem da abstrata).
3. [x] **Etapa 2 — gravação sem perdas (crate):** `save(&Edit)`,
   `blank` (R1, R7–R9, R11, R14) — testes: partes e blocos não editados
   iguais byte a byte; itens travados no mesmo ponto; ordem do esquema;
   tabela com mescla recusada; imagem, lista e estilo novos relidos.
   Feito em `docx/edit.rs`, `write.rs`, `blank.rs`; lacunas entre blocos
   (marcadores, invólucros) copiadas mesmo quando o bloco sai; parágrafo
   dividido: abertura (`w14:paraId`) na primeira parte, quebra de seção
   na última. Num parágrafo reescrito, invólucros `smartTag`/`customXml`/
   `dir`/`bdo` em volta de trechos saem (o texto fica) e símbolos
   (`w:sym`) viram o caractere Unicode. Outros filhos de `w:r` que o
   modelo não entende (`w:pgNum`, `w:contentPart`, datas) ficam inteiros
   como item guardado e invisível (`KeptKind::Hidden`; revisão 2026-12,
   teste `unknown_run_content_survives_rewriting_the_paragraph`); a quebra
   `w:br` com `clear` continua quebrando a linha e, num parágrafo
   reescrito, sai sem o `clear`. R8 (recusar a operação na célula
   mesclada) é da interface; o crate recusa só tabela inconsistente
   (linha mais larga que a grade, mescla vertical sem célula em cima).
4. [x] **Etapa 3 — app em modo leitura:** `writer.rs`, capability
   `writer`, `Writer.svelte` mostrando o documento, tela Documentos,
   recentes, "Abrir com", bloqueio, anexos no Windows (R2, R19, R22–R24,
   R27) — autoteste `--features selftest`. O crate entrega o alvo de
   link cru: o app só abre `http`, `https` e `mailto` (R21); SVG só por
   `<img>`/`data:`, nunca como HTML. Feito: `writer.rs`, `Writer.svelte`
   com `writer/model.ts` (modelo da tela e conversão para `writer_apply`,
   já usada pela etapa 4), `writer/render.ts` (desenho pelo DOM) e
   `writer/style.ts`; folha contínua na largura da página da primeira
   seção, sem paginação (a da etapa 5); tela Documentos e paleta com
   "Novo documento" e "Abrir documento…"; ProgID `Papeo.docx` e tipo no
   `Info.plist`; autoteste `writer_case`. Links para marcadores do próprio
   documento passaram a navegar depois da etapa 5 (tela e PDF; o modelo
   lê o nome do marcador, `Inline::Mark::name`): no PDF o destino é o
   topo do parágrafo do marcador e vale o primeiro com o nome; marcador
   fora de um parágrafo (em volta de uma tabela inteira) não é alvo, e o
   link fica como texto. Teste `link_to_a_bookmark_goes_to_its_page`;
   na tela, roteiro no navegador com o `devMock` (Ctrl+clique leva o
   cursor ao título marcado). "Salvar como" e "Exportar PDF…" recusam
   com `exists` o nome que só ganhou a extensão e já existe.
5. [x] **Etapa 4 — edição:** `contenteditable` controlado, barra de
   formatação, estilos, listas, tabelas, imagens, desfazer, área de
   transferência, localizar e substituir, salvar e fechar (R4–R10,
   R15–R17, R25, R26, R28) — testes `node` do modelo da interface
   (`tests/writer-*.test.mjs`) e autoteste editando e salvando. Feito:
   `writer/edit.ts` (operações puras: digitar, apagar, Enter com o estilo
   seguinte, juntar, formatar trecho e parágrafo, estilo, listas,
   tabelas, imagens, colar, localizar e substituir), `writer/dom.ts`
   (seleção ↔ posição), `Toolbar.svelte`, `FindBar.svelte`; desfazer por
   cópias do corpo (digitação seguida é um passo); envio ao backend 300 ms
   depois da última mudança e antes de salvar ou fechar. No crate,
   `Document::style_format` (aparência de cada estilo, inclusive os
   embutidos ausentes, para a tela) e `fonts.rs` (famílias das fontes do
   sistema pela tabela `name`; a etapa 5 usa as mesmas pastas). Decisões:
   a imagem muda de tamanho por uma barra de largura (porcentagem da
   largura do texto) em vez de alça de arrastar; colar de outro documento
   do Papeo (ou de outra abertura do mesmo, identificada por um valor
   aleatório) tira links e imagens (os índices e as partes são do outro
   arquivo), e o trecho colado passa por uma lista do que o editor cria;
   trecho travado colado vira o texto que mostra; Enter no fim de título
   usa o `w:next` do estilo (ou Normal nos títulos embutidos); juntar com
   o parágrafo que termina uma seção faz o junto vir dele (a quebra mora
   nas propriedades do original); edição recusada pelo backend faz salvar
   recusar e fechar perguntar até um envio dar certo.
6. [x] **Etapa 5 — motor de páginas, PDF e impressão** (R18): fontes e
   modelagem (`harfrust` 0.15, o mesmo `read-fonts` 0.46 do `skrifa`),
   linhas e parágrafos, páginas, seções, cabeçalho e rodapé, tabelas e
   imagens, gravação do PDF e app (exportar, imprimir, abrir no leitor)
   num commit só, porque as partes só se testam juntas — testes
   `crates/papeo-office/tests/docx_pdf.rs` com as fontes livres do
   `papeo-pdf`: páginas, quebras, seções, cabeçalho e rodapé com número
   de página, "manter com o próximo" e viúvas em várias posições da
   página, cabeçalho de tabela repetido, nota de rodapé na página da
   chamada, links só `http`/`https`/`mailto`, imagem, fonte ausente,
   mesmos bytes em duas exportações, texto lido de volta pelo
   `papeo-pdf`; conferência visual contra o PDF do LibreOffice 26 do
   mesmo `.docx` (o Word não está nesta máquina). Decisões: "Imprimir"
   abre o PDF no leitor (só na memória), de onde a pessoa imprime (o
   leitor já tem a impressão por páginas da spec 36), em vez de uma
   segunda impressão; a fonte de reserva é a Noto Sans do `papeo-pdf`
   (`sans_font`), sem outra cópia no binário; o modelo passou a ler as
   margens internas das células (`Table::cell_margins`, `tblCellMar`).
   Limites conhecidos: várias colunas saem numa coluna só; imagem
   flutuante sai no lugar da âncora, como em linha; linha de tabela mais
   alta que a página não é dividida; deslocamento vertical por
   `w:position` (sem `vertAlign`) não é lido; campo `PAGE` no corpo mostra
   o resultado gravado (nos cabeçalhos e rodapés é calculado); caractere
   que nenhuma fonte tem sai com o glifo vazio. Revisão independente
   corrigida: `gridSpan`/`gridBefore` limitados a 1000 colunas (arquivo
   hostil alocava a grade inteira), margens extremas sem estouro, ordem
   e alinhamento de parágrafos da direita para a esquerda, notas
   chamadas em células, buscas lineares nas tabelas e nas quebras,
   teto de 400 megapixels de imagens por exportação (o resto vira
   quadro), JPEG só de 8 bits sem codificação aritmética, margens de
   célula por lado (`nil`, herança do estilo) e o nome da fonte no erro
   `pdfFont`.
7. [ ] Conferência manual no Windows e no Mac, incluindo abrir no Word os
   arquivos salvos (R14) e a matriz visual do editor.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | etapa 2, crate: `new_list_image_and_style_read_back` (A4, margens 2,5 cm, estilos de título) | não verificado | não verificado |
| R7–R9, R11 | etapa 2, crate: `saving_keeps_what_was_not_edited`, `reformatting_writes_props_in_schema_order`, `splitting_a_paragraph_keeps_one_section_break`, `deleting_and_inserting_blocks`, `table_rows_columns_and_merges`, `new_list_image_and_style_read_back`, `resized_image_and_restarted_list`, `invalid_edits_are_refused` | não verificado | não verificado |
| R14 | etapa 2: amostra (`samples_for_manual_check`) aberta pelo LibreOffice 26 com todo o texto, lista, tabela e imagem (Windows, 2026-12-06); Word não conferido | não verificado | não verificado |
| R2, R24, R27 | etapa 3, autoteste `writer_case` (abre por "Abrir com", lê, guarda a edição e salva; bloqueio esconde; fechar libera) | não verificado | `cargo run -p papeo --features selftest`, saída 0 (Windows, 2026-12-06) |
| R3 (tela), R13 (tela), R28 (palavras e zoom) | etapa 3: `tests/writer-model.test.mjs` (modelo e CSS) e captura no navegador com o `devMock` (`work/visual/writer-light.png`) | não verificado | não verificado |
| R28 (zoom ajustado), R29 | navegador com o `devMock` a 760 e 700 px: zoom 70%/60% sem rolagem lateral; zoom escolhido (80%) mantido ao redimensionar; Ctrl+0 volta ao ajuste; sem cursor a barra mostra Normal/Calibri/11; no título, Title/Calibri Light/28 | não verificado | não verificado |
| R4–R10 (tela) | etapa 4: `tests/writer-edit.test.mjs` (operações e a edição que vai ao backend) e roteiro no navegador com o `devMock` (digitar, Enter com estilo seguinte, desfazer e refazer, juntar, listas, linha nova e Tab em tabela, colar, localizar; `work/visual/writer-edit.png`) | não verificado | não verificado |
| R4, R15 | etapa 4, autoteste `writer_case`: digitar na tela (`beforeinput`) e salvar grava o `.docx` | não verificado | autoteste passou (Windows, 2026-12-06) |
| R5 (fontes) | etapa 4, crate: `fonts::tests` (tabela `name`, coleções, lixo) e `lists_system_fonts` (manual, 118 famílias no Windows) | não verificado | não verificado |
| R18 | etapa 5, crate: `docx_pdf.rs` (8 testes, fontes fixas, com arquivo hostil, parágrafo da direita para a esquerda e nota em tabela) e `visual_check_with_system_fonts` (manual: amostra rica em 6 páginas, 0,26 s, comparada ao PDF do LibreOffice; `work/docx-visual/`); autoteste `writer_case`: o documento digitado sai no PDF e "Imprimir" abre no leitor | não verificado | testes do crate e autoteste passaram (49 casos, Windows, 2026-12-06); conferência contra o Word pendente |
| R16–R17, R19, R22, R23, R25 | não verificado | — | — |
| R3 | etapa 1, só o modelo: `formatting_is_inherited_like_word`, `numbering_like_word`, `style_linked_list_starts_at_its_start`, `tables_with_merges_and_style_borders`, `images_and_links`, `sections_headers_notes_and_comments` (Windows, 2026-12-06); a tela fica para a etapa 3 | não verificado | não verificado |
| R12 | etapa 1, só o modelo: `unsupported_content_is_kept_and_shown`, `fields_show_their_last_result`, `hostile_input_and_field_spans` | não verificado | não verificado |
| R13 | etapa 1, só o modelo: `tracked_changes_lock_the_paragraph` | não verificado | não verificado |
| R20 | etapa 1, crate: `refuses_what_is_not_a_docx`, `hostile_input_and_field_spans` (aninhamento sem fim, medidas e números hostis) (mensagens no app na etapa 3) | não verificado | não verificado |
| R21 | etapa 1, crate: `images_and_links` (imagem ligada travada, link externo só como texto, `image()` só para partes ligadas por relação de imagem; `hostile_input_and_field_spans`) | não verificado | não verificado |
| R26 | etapa 1, abertura no crate: `opens_300_pages_quickly` em release, 39 ms (Windows, 2026-12-06); digitação na etapa 4 | não verificado | não verificado |
