# 37 — Editor de PDF

- **Estado:** aprovada (Ygor, 2026-11-30)
- **Versão:** —
- **Relacionadas:** 05 (bloqueio), 06 (arquivos e anexos), 20 (idioma),
  35 (planilhas: salvar, pergunta ao fechar, desfazer), 36 (leitor de PDF)

## Problema

O leitor de PDF do Papeo (spec 36) só lê. Para destacar um trecho,
preencher um formulário, assinar um contrato ou tirar e juntar páginas, a
pessoa ainda precisa sair do Papeo e usar outro programa, muitas vezes pago
ou on-line, que leva o documento para fora do computador.

## Fora do escopo

- Assinatura digital com certificado (ICP-Brasil, PAdES). A assinatura
  daqui é só visual: um desenho ou uma imagem carimbados na página.
- Reescrever parágrafos: refluir texto, trocar fonte ou tamanho, mexer em
  texto de PDF escaneado (sem camada de texto) ou em texto desenhado como
  curvas.
- OCR, compressão ou otimização do arquivo, conversão para Word e para
  imagem.
- Formulários XFA e campos com JavaScript (cálculos, validação, formatação
  por script): os campos aparecem, mas o script do PDF não roda.
- Criptografar, pôr senha ou tirar senha (PDF com senha de abertura segue
  recusado, como na spec 36).
- Comentários em conversa (respostas, estados de revisão), áudio e vídeo.
- Editar PDF de anexo direto no e-mail: o anexo abre no leitor, e editar
  pede "Salvar como" num arquivo do disco.

## Requisitos

### Modo de edição e gravação

- **R1.** O leitor deve ter um modo de edição, ligado por um botão na barra
  e por atalho, com as ferramentas de anotação, formulário, assinatura,
  texto e páginas; fora dele o leitor se comporta como na spec 36.
- **R2.** Quando a pessoa salvar (Ctrl/⌘+S), o Papeo deve gravar as
  alterações no próprio arquivo por temporário e troca atômica; "Salvar
  como" (Ctrl/⌘+Shift+S) grava noutro arquivo e passa a editar o novo.
- **R3.** Quando a alteração permitir (anotações, formulário, assinatura,
  texto), o Papeo deve gravar por atualização incremental: os bytes
  originais ficam iguais e as mudanças vão no fim do arquivo. Mexer em
  páginas reescreve o arquivo inteiro.
- **R4.** O editor deve desfazer e refazer (Ctrl/⌘+Z, Ctrl/⌘+Shift+Z ou
  Ctrl+Y) todas as alterações da sessão, inclusive as de páginas, até a
  janela fechar.
- **R5.** Enquanto houver alteração não salva, o título da janela deve
  mostrar a marca de modificado, e fechar a janela, sair do Papeo ou
  atualizar o app deve perguntar se salva, como nas planilhas (spec 35).
- **R6.** Se o arquivo mudar no disco depois de aberto, então salvar deve
  avisar e oferecer "Salvar como" ou sobrescrever, sem gravar em silêncio.
- **R7.** Se o PDF for de anexo (spec 36 R12), então editar deve funcionar
  e salvar deve pedir "Salvar como", com a cópia marcada como vinda da
  internet (spec 06 R2).
- **R8.** Se o PDF proibir alteração pelas permissões do documento
  (criptografia sem senha de abertura) ou tiver assinatura digital, então
  o Papeo deve avisar antes da primeira alteração: no assinado, que a
  alteração invalida a assinatura; no protegido, que só "Salvar como" sem
  a proteção é possível.

### Anotações

- **R9.** O editor deve criar destacar, sublinhar, riscar e ondulado sobre
  o texto selecionado, com escolha de cor.
- **R10.** O editor deve criar nota (ícone com texto que abre ao clicar),
  caixa de texto (texto visível na página, com cor, tamanho e borda),
  desenho à mão livre (cor e espessura) e formas (retângulo, elipse,
  linha, seta).
- **R11.** A pessoa deve poder selecionar uma anotação, inclusive as que o
  arquivo já trazia, para mover, redimensionar, mudar cor ou texto e
  excluir; anotações de tipos que o Papeo não edita podem ser só excluídas.
- **R12.** Toda anotação gravada pelo Papeo deve levar a aparência pronta
  (aparência normal do PDF), para sair igual em outros leitores, e o autor
  padrão: na primeira anotação o Papeo pede o nome uma vez e o guarda;
  a pessoa troca depois nas Configurações. O Papeo nunca preenche o autor
  com o nome do usuário do sistema.
- **R13.** O painel lateral deve listar as anotações do documento por
  página, com tipo, texto e autor; clicar leva à anotação.

### Formulários

- **R14.** Quando o PDF tiver formulário (AcroForm), o leitor deve mostrar
  os campos de texto, caixa de seleção, botão de opção, lista e lista
  suspensa como controles editáveis, com Tab passando ao próximo campo.
- **R15.** Ao salvar, o Papeo deve gravar os valores e refazer a aparência
  de cada campo alterado, respeitando somente leitura, tamanho máximo e
  campos com o mesmo nome.
- **R16.** O editor deve oferecer "Achatar formulário" (os valores viram
  parte da página e os campos deixam de ser editáveis), só em "Salvar
  como".

### Assinatura visual

- **R17.** A pessoa deve poder criar uma assinatura desenhando (mouse,
  trackpad ou caneta), digitando o nome numa fonte manuscrita embutida no
  Papeo ou importando uma imagem PNG ou JPEG, e carimbá-la na página com
  posição e tamanho ajustáveis.
- **R18.** O Papeo deve guardar até 5 assinaturas para reuso, só neste
  computador, cifradas com a chave do cofre (spec 05), fora do backup e da
  sincronização, e "Esqueci o PIN" deve apagá-las.
- **R19.** O carimbo deve ser gravado como conteúdo da página (não como
  anotação removível por qualquer leitor) e o Papeo deve deixar claro, no
  diálogo, que não é assinatura digital.

### Texto (versão limitada)

- **R20.** A pessoa deve poder adicionar texto em qualquer ponto da página
  (fonte embutida do Papeo, com cor e tamanho), gravado como conteúdo da
  página.
- **R21.** A pessoa deve poder trocar o texto de uma linha existente
  quando a fonte embutida tiver todos os caracteres novos; o texto novo
  usa a mesma fonte, tamanho e cor e fica na mesma linha de base.
- **R22.** Se a fonte não tiver algum caractere, a fonte não estiver
  embutida ou o trecho não puder ser isolado no conteúdo da página, então
  o Papeo deve recusar a troca, dizer o motivo e oferecer cobrir o trecho
  com um retângulo da cor do fundo e escrever o texto novo por cima, com
  aviso de que o texto antigo continua no arquivo.
- **R23.** O editor deve ter "Apagar área" (retângulo branco ou de cor
  escolhida sobre a página), com aviso de que o conteúdo por baixo
  continua no arquivo e não é uma tarja de sigilo.

### Páginas

- **R24.** O painel de miniaturas deve, no modo de edição, permitir
  selecionar várias páginas e girar (90° em cada sentido), excluir,
  duplicar, reordenar arrastando e inserir página em branco.
- **R25.** O editor deve inserir páginas de outro PDF (antes, depois ou no
  fim) e extrair as páginas selecionadas para um PDF novo.
- **R26.** A tela Documentos e a paleta de comandos devem ter "Juntar
  PDFs…": escolher vários arquivos, ordenar e gravar um PDF novo.
- **R27.** Ao reescrever o arquivo, o Papeo deve manter sumário, links
  internos, anotações e campos de formulário das páginas que ficam;
  sumário ou link que aponte para página excluída é removido.

### Segurança, desempenho e plataforma

- **R28.** A leitura do PDF e a montagem do arquivo editado devem rodar no
  processo trabalhador da spec 36 (sem webview, com teto de memória e
  prazo); se ele cair durante a gravação, então o arquivo do disco deve
  ficar como estava e a janela deve manter as alterações para tentar de
  novo ou "Salvar como".
- **R29.** O Papeo não deve executar JavaScript do PDF, inclusive em
  formulários, nem acessar a rede.
- **R30.** Salvar um PDF de 500 páginas com anotações deve levar até 2 s
  por atualização incremental e até 10 s ao reescrever o arquivo, sem
  travar a janela, com progresso acima de 1 s.
- **R31.** O PDF gravado pelo Papeo deve abrir sem erro e com as
  alterações visíveis no próprio leitor do Papeo, no Adobe Acrobat
  Reader, no Preview do macOS, no Chrome/Edge e no Firefox.
- **R32.** Enquanto o app estiver bloqueado (spec 05), as janelas do
  editor ficam escondidas e as alterações não salvas continuam na memória;
  nada é gravado em disco sem pedido da pessoa (sem salvamento
  automático).
- **R33.** Menus, ferramentas e mensagens devem seguir o idioma do Papeo
  (spec 20) e o tema do app; as ferramentas devem funcionar por teclado,
  com rótulos acessíveis.

## Perguntas

- [x] **Escopo:** anotações, formulários, páginas e assinatura visual
  (Ygor, 2026-11-30).
- [x] **Texto existente:** entra em versão limitada (R21, R22) (Ygor,
  2026-11-30).
- [x] **Gravar:** no próprio arquivo, com "Salvar como" (Ygor,
  2026-11-30).
- [x] **Motor:** tudo em Rust (Ygor, 2026-11-30).
- [x] **Biblioteca de gravação:** `lopdf` 0.47 sem recursos padrão
  (Ygor, 2026-11-30). Spike: incremental com prefixo intacto e anotação
  desenhada pelo `hayro`, reescrita e junção em menos de 10 ms com 500
  páginas, 0 problemas no qpdf em 20 arquivos gravados, 2 400 PDFs
  mutados sem queda, +486 KB no binário. A gravação própria sobre
  `hayro-syntax` exigiria modelo de objetos, serializador e tabela de
  referência do zero (a API só lê). Defeitos em aberto do `lopdf` e as
  medidas estão no Design.
- [x] **Autor das anotações (R12):** pedido uma vez na primeira anotação,
  guardado como padrão e editável nas Configurações (Ygor, 2026-11-30).
- [x] **Assinaturas guardadas (R18):** até 5, cifradas, apagadas por
  "Esqueci o PIN" (Ygor, 2026-11-30).
- [x] **Requisitos R1–R33:** aprovados (Ygor, 2026-11-30).
- [ ] **Fonte manuscrita (R17):** qual fonte livre (OFL) embutir, e com
  quanto custo no binário (meta: até 200 KB). (spike)

## Design (preliminar; fecha depois do spike)

- **Modelo de edição:** a janela não altera o PDF a cada ação. O editor
  guarda uma lista de operações (`AddAnnot`, `EditAnnot`, `DeleteAnnot`,
  `SetField`, `Stamp`, `AddText`, `ReplaceText`, `Cover`, `RotatePages`,
  `DeletePages`, `MovePages`, `InsertPages`…) com os dados que cada uma
  precisa. Desfazer e refazer andam nessa lista (R4). A prévia na tela
  vem do trabalhador: ele aplica as operações sobre o original na memória
  e redesenha só as páginas tocadas; anotações em edição ficam numa
  camada da interface por cima da página até a pessoa soltar. Montar o
  arquivo a partir do original e da lista leva milissegundos (spike:
  menos de 10 ms com 500 páginas), então a prévia é o próprio arquivo
  montado, reaberto pelo `hayro`.
- **Coordenadas:** as operações chegam em pontos no espaço da página
  como ela aparece na tela (origem no topo, já com `/Rotate` e a caixa de
  recorte), o mesmo da camada de texto. O `papeo-pdf` converte para o
  espaço do PDF pela inversa da transformação inicial do `hayro`; texto e
  caixas de texto em página girada recebem `/Matrix` para ficar de pé.
- **Gravação (`crates/papeo-pdf`, módulo novo `edit/`, com `lopdf` 0.47
  sem recursos padrão):**
  - incremental: novos objetos e objetos trocados (página, `/Annots`,
    campos, `/AcroForm`) no fim, com tabela de referência nova (`xref`
    comum ou fluxo de `xref`, conforme o original) e `/Prev` para a
    anterior (R3);
  - reescrita completa para páginas (R24–R27): copia só os objetos
    alcançáveis a partir das páginas mantidas, renumera, refaz árvore de
    páginas, sumário, destinos nomeados e `/AcroForm`;
  - aparências geradas por nós: anotações de texto, formas e tinta em
    fluxos de conteúdo simples; texto e campos em Helvetica padrão com
    `WinAnsiEncoding` (sem embutir) quando todos os caracteres couberem,
    senão fonte embutida com subconjunto (R12, R15, R20);
  - troca de texto (R21, R22): interpreta o fluxo de conteúdo da página
    até o operador do trecho, confere a fonte (embutida, com
    `ToUnicode` ou codificação simples que mapeie todos os caracteres
    novos de volta a glifos existentes) e reescreve só aquele operador
    num fluxo novo; caso contrário recusa;
  - todo arquivo gravado é relido pelo próprio `papeo-pdf` antes da
    troca: se não abrir ou perder páginas, a gravação é recusada (R28);
  - o `hayro` continua sendo o porteiro (abre e valida o original); o
    `lopdf` só lê PDF que o `hayro` já abriu e cuja contagem de páginas
    coincide com a dele;
  - defeitos conhecidos do `lopdf` 0.47 e medidas: #575 (reescrita de
    arquivo com histórico incremental pode manter `/Prev` velho) → tirar
    `/Prev` do trailer antes de reescrever e reler; #615 (pânicos em
    funções com argumentos extremos e no preditor PNG) → argumentos só
    nossos e tudo no trabalhador; PDFs fora do padrão que o `lopdf` não
    lê → o leitor abre, o editor recusa com mensagem; criptografia
    (#574, #608, #623) → PDF cifrado não é editado até a tarefa 3
    decidir o caminho do R8.
- **Processo:** o trabalhador ganha pedidos `apply` (prévia) e `build`
  (bytes do arquivo final), com prazo maior para `build`; o app grava em
  temporário e troca, como o "Salvar uma cópia" (R2, R28). Detecção de
  mudança no disco pelo tamanho e data guardados ao abrir (R6).
- **Dados persistidos:** autor padrão das anotações (R12) como campo novo
  opcional nas configurações (`settings.rs`, ausente = ainda não
  perguntado; entra no backup como as demais preferências);
  `signatures.bin` cifrado com a chave do cofre (R18), fora do backup e
  da sincronização, apagado por "Esqueci o PIN".
- **Comandos e permissões:** capability `pdf` ganha `pdf_edit_apply`,
  `pdf_edit_undo`, `pdf_edit_redo`, `pdf_save`, `pdf_save_as`,
  `pdf_annots`, `pdf_fields`, `pdf_insert_from` (diálogo do sistema),
  `pdf_extract` e `pdf_signatures`; `default` e `docs`
  ganham `pdf_merge` (R26). Nenhum recebe caminho da janela; o backend
  identifica o documento pelo rótulo. `api.ts`, `devMock.ts` e o mock do
  leitor acompanham.
- **Concorrência:** gravação e conversa com o trabalhador fora da thread
  principal; registro com lock próprio, nunca junto do `AppState::lock()`.
- **Segurança:** o JavaScript e as ações do PDF seguem ignorados (R29);
  operações chegam da janela como dados validados (páginas no intervalo,
  retângulos finitos e dentro de tetos, texto com teto de tamanho,
  imagens de assinatura com teto de pixels); o trabalhador recusa PDF
  gravado que não reabre.
- **Plataformas:** caneta e pinça pelos eventos de ponteiro da webview
  nos dois sistemas; conferência de compatibilidade (R31) no Acrobat
  Reader e no navegador nos dois, Preview só no macOS.

## Tarefas

1. [x] Spike (fora do repositório, `work/spike-pdf-edit/`): gravação
   incremental própria sobre `hayro-syntax` × `lopdf`; medir tamanho no
   binário, tempo em 500 páginas, PDFs reais com fluxo de `xref`,
   objetos em fluxo e arquivos já com atualização incremental; conferir
   que o `hayro` desenha a aparência das anotações gravadas; escolher a
   fonte manuscrita. Resultado em `RESULTADOS.md` e decisão do Ygor.
   Feito: `lopdf` 0.47 aprovado; a fonte manuscrita fica para a tarefa 6.
2. [x] `papeo-pdf/edit`: modelo de operações, gravação incremental,
   aparências de anotações e de texto, releitura de conferência (R3, R9,
   R10, R12, R20, R23) — testes de unidade sobre PDFs gerados.
   Feito: `edit::build(&Document, &[Op])` com destacar, sublinhar,
   riscar, ondulado, nota, caixa de texto, tinta, retângulo, elipse, linha
   e seta (aparência pronta, `/NM`, autor em `/T` só quando preenchido),
   excluir e trocar anotação pela posição na `/Annots` bruta (balão sai
   junto, no fim; campo de formulário recusado), texto adicionado e
   cobrir área como conteúdo da página (fecha os `q` que o original deixa
   abertos). Coordenadas da tela convertidas pela inversa da transformação
   do `hayro` (0/90/180/270 e caixa de recorte deslocada testados).
   Recusas: página fora, ponto fora da página com margem de 72 pt, cor,
   corpo, espessura, caractere fora do WinAnsi, orçamentos da lista
   (10 000 operações, 200 000 caracteres, 200 000 pontos de desenho),
   PDF cifrado, tabela de referência refeita pelo `lopdf` (fica para a
   reescrita), página repetida na árvore, números de objeto esgotados.
   Conferência: o `hayro` reabre e confere páginas e anotações das
   páginas editadas. Texto em Helvetica padrão com `WinAnsiEncoding`, sem
   embutir: a fonte embutida do R20 (outros alfabetos) fica para a
   tarefa 6. 21 testes de integração + 9 de unidade; revisão independente
   com 1 alto (ondulado sem teto), 5 médios (custo quadrático no texto,
   tabela refeita sem `/Prev`, números de objeto, página repetida, índice
   frágil com balão) e baixos corrigidos com teste; aceitos: custo
   O(operações × anotações) com `/Annots` enorme (prazo do trabalhador) e
   `/Rotate` nas anotações de texto (a aparência já sai de pé).
   PDFs reais (4 amostras do spike): 1–9 ms por gravação, qpdf sem
   problemas.
3. [ ] Trabalhador e app: `apply`/`build`, salvar, salvar como, desfazer,
   pergunta ao fechar/sair/atualizar, mudança no disco, anexo, bloqueio
   (R2, R4–R8, R28, R32) — autoteste.
4. [ ] Interface de anotações: modo de edição, ferramentas, seleção e
   painel de anotações (R1, R9–R11, R13, R33).
5. [ ] Formulários: leitura dos campos, controles, aparências, achatar
   (R14–R16).
6. [ ] Assinatura visual e texto adicionado (R17–R20).
7. [ ] Troca de texto limitada, cobrir e apagar área (R21–R23).
8. [ ] Páginas: reescrita completa, miniaturas editáveis, inserir de
   outro PDF, extrair, "Juntar PDFs…" (R24–R27).
9. [ ] Desempenho e compatibilidade (R30, R31); conferência manual no
   macOS e no Windows.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R3, R9, R10, R12, R23 | testes `tests/edit.rs` (prefixo intacto, cada tipo com `/AP` desenhado, excluir/trocar, cobrir); app e interface nas tarefas 3–4 | — | ok (testes) |
| R20 | texto adicionado legível na posição, em todas as rotações (`added_text_*`); só alfabetos do WinAnsi até a tarefa 6 | — | parcial |
| R1, R2, R4–R8, R11, R13–R19, R21, R22, R24–R33 | não verificado | — | — |
