# 37 — Editor de PDF

- **Estado:** implementada (aprovada pelo Ygor em 2026-11-30; conferência manual da tarefa 9 pendente)
- **Versão:** 0.21.0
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
- [x] **Fonte manuscrita (R17):** Dancing Script (OFL, ~118 KB no
  binário); para texto fora do WinAnsi (R20), Noto Sans (OFL, ~431 KB) no
  app (Ygor, 2026-11-30). No PDF, só o subconjunto dos glifos usados.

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
    (#574, #608, #623) → PDF cifrado não é editado (erro
    `editEncrypted`); "Salvar como" sem a proteção (R8) entra com a
    reescrita da tarefa 8.
- **Processo:** o trabalhador ganha os pedidos `Edit` (payload: a lista
  inteira de operações em JSON; monta o arquivo a partir do original e
  passa a mostrar o editado, lista vazia volta ao original; prazo de
  60 s) e `Bytes` (o arquivo do documento mostrado); `Meta` passa a dizer
  se o documento tem assinatura digital (`signed`, R8). Prévia e gravação
  usam o mesmo arquivo montado. O app guarda a lista, o cursor do
  desfazer, o ponto salvo e, na primeira edição, os bytes originais; se o
  trabalhador cair, a próxima edição ou gravação o refaz com o original e
  as operações aplicadas (R28). Grava em temporário e troca, como o
  "Salvar uma cópia" (R2), e põe de novo a marca de arquivo vindo da
  internet quando o arquivo era de anexo ou já a tinha (R7). Mudança no
  disco pelo tamanho e data guardados ao abrir e a cada gravação (R6).
- **Dados persistidos:** autor padrão das anotações (R12) como campo novo
  opcional nas configurações (`settings.rs`, ausente = ainda não
  perguntado; entra no backup como as demais preferências);
  `signatures.bin` cifrado com a chave do cofre (R18), fora do backup e
  da sincronização, apagado por "Esqueci o PIN".
- **Comandos e permissões:** capability `pdf` ganha `pdf_edit` (uma
  operação nova), `pdf_undo`, `pdf_redo`, `pdf_save` (`force` depois de
  `changedOnDisk`; `needsSaveAs` no anexo), `pdf_save_as` (diálogo do
  sistema; `exists` quando o `.pdf` acrescentado já existe,
  `openElsewhere` quando outra janela mostra o destino),
  `pdf_cancel_close` (a pessoa cancelou a pergunta; a saída do app para)
  e `pdf_close` passa a aceitar `discard`; o evento `pdf-ask-close` pede a
  pergunta Salvar / Não salvar / Cancelar. Na tarefa 4: `pdf_annots`
  (anotações da página como está agora, com a posição na `/Annots` bruta e,
  quando o Papeo sabe refazê-la, o tipo no formato das operações),
  `pdf_author` e `pdf_set_author` (autor padrão, R12; o campo
  `annotation_author` das configurações também muda pelas Configurações).
  Na tarefa 5: `pdf_fields` (campos da página com nome, tipo, valor, opções e widgets na tela) e `pdf_save_as` com `flatten` (cópia achatada, R16). Nas próximas tarefas: `pdf_insert_from` (diálogo do sistema),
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
   junto; campo de formulário recusado; regra do balão revista na
   tarefa 4), texto adicionado e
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
3. [x] Trabalhador e app: `apply`/`build`, salvar, salvar como, desfazer,
   pergunta ao fechar/sair/atualizar, mudança no disco, anexo, bloqueio
   (R2, R4–R8, R28, R32) — autoteste.
   Feito: pedidos `Edit` e `Bytes` no trabalhador; comandos `pdf_edit`,
   `pdf_undo`, `pdf_redo`, `pdf_save`, `pdf_save_as`, `pdf_cancel_close`
   e `pdf_close(discard)` na capability `pdf`; `pdf_meta` com `signed`,
   `attachment` e o estado da edição (`rev`, páginas, desfazer/refazer,
   modificado). Erro de uma operação não muda a lista. Título com " •"
   enquanto modificado; fechar a janela, sair do Papeo (fila única com as
   planilhas) e atualizar o app perguntam ou recusam. Gravação com
   temporário e troca, conferência de mudança no disco, marca da
   internet mantida, comandos recusados com o app bloqueado. A interface
   que usa tudo isso (botões, atalhos, pergunta) é da tarefa 4; as
   imagens das páginas devem levar `?v=<rev>` para não reaproveitar a
   versão anterior. "Salvar uma cópia" (spec 36) continua copiando o
   arquivo do disco, sem as alterações não salvas. R8 no protegido:
   por ora o editor recusa (`editEncrypted`). Gravação com `sync_all`
   antes da troca; no macOS o arquivo trocado mantém as permissões. Se o
   trabalhador cair no meio de uma edição ou gravação, o app o refaz e
   tenta uma vez mais. Pendências da tarefa 4: escutar `pdf-ask-close` e
   fechar com `pdf_close(true)` depois de "Não salvar"; limpar o aviso de
   queda do trabalhador quando uma edição ou gravação der certo e pedir
   as imagens de novo. Limite conhecido: perto de 500 MB, original,
   editado e cópia no trabalhador podem passar do teto de memória
   (erro `memory`); dois "Salvar como" de janelas diferentes para o
   mesmo arquivo novo, ao mesmo tempo, não são impedidos.
   Revisão independente: 1 alto (PDF acima de 160 MB não salvava: teto
   da resposta do trabalhador) e 5 médios (sem `sync_all`, permissões,
   nova tentativa depois da queda, `pdf_meta` esperando no runtime,
   autoteste da ACL) corrigidos; baixos corrigidos, menos o "Salvar
   como" duplo.
4. [x] Interface de anotações: modo de edição, ferramentas, seleção e
   painel de anotações (R1, R9–R11, R13, R33).
   Feito: `papeo-pdf::annots` lê as anotações da página (posição bruta,
   tipo, retângulo na tela, cor, texto, autor e, para os tipos que o
   Papeo grava, a anotação no formato das operações; links, balões e
   campos ficam fora da lista). Modo de edição pelo botão "Editar" e por
   Ctrl/⌘+E; barra com selecionar, destacar, sublinhar, riscar,
   ondulado (sobre o texto selecionado), nota, caixa de texto, desenho à
   mão livre, retângulo, elipse, linha e seta, sete cores, espessura e
   tamanho do texto; selecionar mostra a caixa com alças (mover,
   redimensionar quando o tipo permite, trocar cor, Delete exclui, setas
   movem 1 pt ou 10 com Shift, Enter ou duplo clique editam o texto da
   nota e da caixa); tipos que o Papeo não refaz só podem ser excluídos.
   Desfazer/refazer (Ctrl/⌘+Z, Ctrl/⌘+Shift+Z, Ctrl+Y), Salvar
   (Ctrl/⌘+S com alterações; sem, continua "Salvar uma cópia") e
   Ctrl/⌘+Shift+S "Salvar como". Perguntas na faixa abaixo da barra:
   autor na primeira anotação, documento assinado antes da primeira
   alteração, fechar com alterações (Salvar / Não salvar / Cancelar) e
   arquivo mudado no disco (Salvar como / Sobrescrever / Cancelar). Aba
   "Anotações" no painel lateral, por página, com tipo, texto e autor;
   clicar leva à anotação e a seleciona. Imagens com `?v=<rev>`; aviso de
   queda do trabalhador some quando uma alteração dá certo. Autor também
   em Configurações → Arquivos → Documentos. A camada de edição gira com
   a página; o campo de texto aparece girado quando a visualização está
   girada.
   Índices: a posição que `pdf_annots` lê no documento mostrado é a que a
   próxima operação usa, refeita a lista inteira desde o original; por
   isso excluir tira o balão (`/Popup`) da anotação na hora (desloca as
   seguintes) e trocar passa o balão para a anotação nova (mesma posição).
   Leitura com tetos por anotação e por página (200 000 caracteres e
   200 000 pontos somados; entradas repetidas contam de novo): acima
   deles, ou com texto cortado, a anotação só pode ser excluída. Números
   não finitos caem no padrão; espessura e corpo ficam nos intervalos da
   edição. Na caixa de texto, a cor vem do `/DA` (o `/C` é o fundo).
   Trocar (mover, cor, texto) uma anotação de outro programa grava a
   versão do Papeo: perde texto formatado (`/RC`), opacidade (`/CA`),
   assunto, datas e o vínculo das respostas (`/IRT`). Revisão
   independente: 1 alto (índice errado depois de excluir anotação com
   balão) e 5 médios (tetos somados por página, texto cortado e
   atributos perdidos ao trocar, cor da caixa de texto, atalhos roubando
   Enter e setas de botões, números não finitos) corrigidos com teste ou
   registrados; baixos corrigidos (corrida antes das perguntas, pergunta
   de autor com o app bloqueado, prévia de mover, lista do painel
   recomeçando, traço longo).
5. [x] Formulários: leitura dos campos, controles, aparências, achatar
   (R14–R16).
   Desenho: o campo é identificado pelo nome completo (os `/T` da
   hierarquia unidos por ponto); `setField { name, value }` vale para todos
   os campos com esse nome no `/AcroForm` (R15) e não tem página. Valores:
   texto (`text`), estado de caixa ou botão de opção (`state`, o nome do
   estado ligado do widget; `null` desliga) e escolha (`choice`, os valores
   de exportação). Recusas: campo inexistente, somente leitura, tipo
   trocado, texto maior que `/MaxLen`, opção ou estado que o campo não tem,
   caractere fora do WinAnsi (fonte embutida na tarefa 6). A aparência de
   texto, suspensa e lista é refeita em Helvetica (corpo e cor do `/DA`;
   corpo 0 ajusta ao campo; fundo e borda do `/MK`; giro do `/MK /R`);
   caixa e opção trocam só o `/AS`. Preencher tira o `/XFA` (formulário
   híbrido mostraria o valor antigo). Os campos aparecem em modo de leitura
   e de edição (com uma ferramenta de desenho ativa, ficam inertes);
   preencher é uma operação como as outras (desfazer, marca de
   modificado, aviso de documento assinado). "Achatar formulário" (R16):
   "Salvar como achatado…" grava uma cópia com as aparências visíveis no
   conteúdo das páginas, sem widgets e sem `/AcroForm`; a janela continua
   no documento atual (a cópia não é o arquivo editado).
   Feito: `papeo-pdf::forms` lê os campos com widget na página (texto,
   várias linhas, senha, pente, caixa, opção, suspensa com ou sem texto
   livre, lista simples ou múltipla; botões de ação, assinatura, seleção de
   arquivo e widgets escondidos ficam fora), na ordem da `/Annots` (a do
   Tab). `edit::field` grava `setField` (só o último valor de cada nome é
   montado) e `edit::flatten` achata. Somente leitura, `/MaxLen`, quebra de
   linha e opções valem de todos os campos com o nome. Achatar refaz antes a
   aparência de texto e listas sem `/AP` (ou todas, com
   `/NeedAppearances`) e põe o `/DR` do formulário nas aparências sem
   recursos próprios. Comandos `pdf_fields` e `pdf_save_as(flatten)`;
   `pdf_meta` com `form`. "Salvar como achatado…" na barra de edição sugere
   "<nome> (achatado).pdf" e recusa o arquivo da própria janela
   (`flattenOwnFile`). Interface: controles HTML por cima dos widgets
   (`FormLayer`), valor gravado ao sair do campo ou Enter, Escape desfaz o
   digitado; salvar, Ctrl/⌘+S e Ctrl/⌘+W gravam antes o campo em
   digitação; a página que sai da tela grava o rascunho. Limites conhecidos:
   o giro do widget (`/MK /R`) vale na aparência gravada, mas o controle na
   tela fica na horizontal; achatar documento assinado não avisa (é uma
   cópia); fechar pelo botão da janela com um campo em digitação não grava
   o rascunho; caracteres fora do WinAnsi viram `?` na aparência das opções
   do arquivo e são recusados no texto digitado (fonte embutida na tarefa
   6). Revisão independente: 2 altos (achatar por cima do próprio arquivo;
   campo sem aparência saía vazio no achatado) e 5 médios (recursos do
   `/DR`, Escape gravando, atributos só do primeiro campo homônimo, custo
   de `/T` e `/Kids` enormes, rascunho perdido) corrigidos com teste ou
   autoteste; baixos corrigidos (retângulo não finito, `/I` com a posição
   bruta, aparências repetidas, estado só de `/N`, botão Salvar), menos os
   limites acima. Reconferência: com `/NeedAppearances`, uma aparência
   existente só é refeita se o valor couber na Helvetica (senão a do
   arquivo fica); o `/DR` vira um objeto só, referenciado pelas aparências;
   o rascunho em gravação não é gravado de novo ao desmontar.
6. [x] Assinatura visual e texto adicionado (R17–R20).
   Feito: operação `stamp { page, rect, color, mark }` com `mark` traço
   (`ink`, pontos de 0 a 1 no retângulo, origem no topo), nome digitado
   (`typed`, até 200 caracteres numa linha, na Dancing Script) ou imagem
   (`image`, PNG em base64 até 8 MB; até 4 096 px de lado e 4 milhões de
   pixels; transparência em `/SMask`; a mesma imagem em vários carimbos
   vira um objeto só; 32 MB de imagens distintas por lista). O
   carimbo vai para o conteúdo da página (`q … cm … Q`), de pé na tela em
   página girada; nenhuma anotação é criada (R19). O nome digitado cabe na
   altura e na largura do retângulo, centrado. Texto adicionado (R20) usa a
   Helvetica quando cabe no WinAnsi e, senão, a Noto Sans embutida (latim
   estendido, grego, cirílico); caractere que nem ela tem (CJK, árabe,
   emoji) é recusado com `charset`. As fontes embutidas vão em subconjunto
   (`subsetter`) como Type0/`Identity-H`, com larguras e `/ToUnicode`
   (texto buscável e extraível), uma por montagem, com os glifos de todas
   as páginas; sem formatação complexa (um glifo por caractere). Guardadas
   (R18): `signatures.bin` cifrado com chave aleatória do cofre de senhas,
   até 5, imagem guardada até 2 MB; comandos `pdf_signatures`,
   `pdf_signature_save`, `pdf_signature_delete`; "Esqueci o PIN" apaga o
   arquivo e a chave. Interface: botão "Assinatura" abre o diálogo
   (desenhar, digitar com prévia na mesma fonte, importar PNG/JPEG reduzido
   a 1 200 px e convertido em PNG; lista das guardadas com usar e excluir;
   aviso de que não é assinatura digital); a assinatura escolhida vira a
   ferramenta de carimbo (clique centra um carimbo de 160 pt; arrasto
   define a largura; a proporção é mantida). Ferramenta "Texto na página":
   clique abre o campo no ponto; Ctrl/⌘+Enter ou sair do campo grava, Esc
   cancela. Texto e assinatura começam em preto, com a cor própria.
   Lista guardada que não abre (falha do cofre, chave ausente) não é
   regravada: o diálogo avisa e oferece "Apagar as guardadas". Texto
   recusado mantém o campo aberto com o digitado.
   Limites: valores de campo de formulário continuam só no WinAnsi
   (aparência em Helvetica); o traço desenhado é guardado numa proporção
   fixa de 3:1 e com até 6 000 pontos; caracteres que dividem o mesmo glifo
   (espaço sem quebra, sinal de ohm) são extraídos como o primeiro usado; no
   macOS a chave fica num arquivo da mesma pasta (a cifra protege a cópia
   isolada do arquivo). Revisão independente: 2 médios (imagem repetida
   duplicada a cada carimbo; chave refeita numa falha passageira do cofre,
   perdendo as guardadas) e baixos (teto do traço, texto perdido com o
   editor ocupado, entrelinha, imagem decodificada a cada leitura)
   corrigidos; os demais ficaram como limites acima.
7. [x] Troca de texto limitada, cobrir e apagar área (R21–R23).
   Feito: `edit::retext` lê o `/Contents` da página com um leitor de fluxo
   próprio (posição de cada operador nos bytes; imagens embutidas puladas;
   fluxo que não lê com segurança não lista nada), segue o estado gráfico
   e de texto (`cm`, `q`/`Q`, `Tf`, `Td`/`TD`/`Tm`/`T*`, `Tc`/`Tw`/`Tz`/
   `TL`/`Ts`/`Tr`, cor de preenchimento cinza/RGB/CMYK) e junta os
   operadores de texto de uma linha (mesmo `BT`, fonte, corpo, cor e modo,
   na mesma linha de base, sem desenho no meio) num trecho. Larguras de
   `/Widths` ou `/W`; Unicode pelo `/ToUnicode` ou pela codificação (WinAnsi,
   ASCII nas outras bases, `/Differences` com nomes conhecidos). Comando
   `pdf_text_runs(page)`: trechos da página do original com as trocas da
   lista (texto, retângulo e corpo na tela, cor, linha de base para escrever
   por cima, caracteres aceitos, motivo de recusa e a cor de fundo em volta,
   lida da imagem da página mostrada). Operação `replaceText { page, run,
   text }`: uma linha (até 1 000 caracteres), só com caracteres que a fonte
   do trecho já desenha nesta página (código usado com ela e lido de volta
   como um caractere); espaço sem glifo vira avanço de um terço do corpo no
   `TJ`. Reescreve no lugar só os operadores do trecho (o primeiro vira `TJ`
   com o texto novo, os outros ficam vazios; `'` e `"` mantêm a mudança de
   linha), o resto dos bytes do fluxo fica igual, e só o fluxo que mudou é
   objeto novo. Recusas (R22, erro `textLocked`): fonte não embutida, Type3,
   Type0 que não é `Identity-H`, caractere sem Unicode, texto invisível;
   caractere fora da fonte é `charset`. Interface: ferramenta "Editar texto"
   (contorna os trechos; clique abre o campo com o texto; Enter troca, Esc
   cancela); quando não dá, diz o motivo e oferece "Cobrir e escrever por
   cima" (retângulo da cor do fundo e o texto novo em Helvetica/Noto Sans no
   mesmo corpo, cor e linha de base, avisando que o antigo continua no
   arquivo; só em trecho na horizontal). "Apagar área" (R23): arrastar um
   retângulo branco ou da cor escolhida, com o aviso de que não é tarja de
   sigilo. Limites: texto dentro de formulários (`Do`) e texto acrescentado
   nesta mesma edição não aparecem como trechos (desfazer serve); a largura
   do texto novo não é ajustada (pode encostar no seguinte); palavras a
   mais de meio corpo de distância (colunas, rótulo e valor) são trechos
   separados; cobrir e escrever são duas operações no desfazer (se a
   segunda falhar, a cobertura fica até desfazer); texto em espaço de cor
   nomeado (ICC) é escrito por cima em preto; fonte simples embutida sem
   `/ToUnicode` nem `/Encoding` não troca (`noUnicode`); conteúdo com
   filtro que não é `FlateDecode` não lista trechos; um operador cujos
   operandos ficam no fluxo anterior do `/Contents` perde esses operandos
   na leitura (posição errada, sem mexer nos bytes). Tetos: 32 MB de
   conteúdo descomprimido (o teto vale durante a descompressão), 400 mil
   instruções, 256 fontes e um orçamento de passos por `/W` e
   `/ToUnicode`; só as fontes usadas por `Tf` são lidas. Revisão
   independente: 5 médios (laço sem teto na cor de fundo, faixas repetidas
   de `/W`/`/ToUnicode`, custo de cada listagem, colunas juntadas,
   descompressão antes do teto) e baixos (fonte simples sem Unicode,
   `#xx` em nomes, `ID` dentro de nome, somas sem conferência, caracteres
   por trecho, campo aberto ao trocar de ferramenta, Enter repetido, lista
   velha, dependência do efeito) corrigidos com teste; os demais ficaram
   como limites acima.
8. [x] Páginas: reescrita completa, miniaturas editáveis, inserir de
   outro PDF, extrair, "Juntar PDFs…" (R24–R27).
   Feito: operações `rotatePages { pages, quarters }` (1 a 3 quartos no
   sentido horário), `deletePages` (uma página fica), `movePages { pages,
   to }` (as páginas juntas na posição `to` da lista sem elas),
   `duplicatePages` (a cópia logo depois), `insertBlank { at, width,
   height }` e `insertPages { at, source }`, com as posições como estão
   quando a operação se aplica, como as outras. `edit::pages` planeja a
   lista: cada página final é uma base (as do original, depois as
   acrescentadas) com quartos de volta; as operações de conteúdo passam a
   dizer a base e o giro daquela hora (coordenadas da tela girada; a
   conversão usa a página girada como estava), e a cópia recebe as
   operações que a base já tinha. Montagem: (0) com páginas acrescentadas,
   um documento combinado pelo `lopdf` (atributos herdados copiados para a
   página, árvore plana, PDF inserido renumerado inteiro e os campos dele
   no `/AcroForm`; a cópia ganha as anotações copiadas, balões religados,
   e os widgets viram mais um widget do mesmo campo, separando o campo
   fundido no widget); (1) a montagem incremental de sempre; (2) a
   reescrita completa com a ordem final, `/Rotate` somado, `/Prev` e
   `/XRefStm` tirados, objetos soltos podados, conferida pelo `hayro`.
   Limpeza do R27 quando sai página: item do sumário que aponta para ela
   sai e os filhos sobem; link para ela perde o destino (a anotação fica,
   sem ação, para as posições da lista não mudarem); destinos nomeados e a
   ação de abertura que apontam para ela saem; widgets dela saem da árvore
   de campos (o campo sem widget sai, `/CO` acompanha). Com ordem mudada
   (excluir, mover, inserir no meio), estrutura de acessibilidade
   (`/StructTreeRoot`, `/MarkInfo`), artigos e rótulos de página saem.
   Trabalhador: `AddSource` (documento de origem aberto pelo `hayro`, até
   64), `Extract { pages }` e `Merge`. App: `pdf_insert_from(at)` (diálogo
   do sistema; o PDF fica na edição da janela e volta ao trabalhador
   refeito; até 256 MB por janela, `sourceTooLarge`), `pdf_extract(pages)`
   (diálogo de salvar; grava as páginas do documento mostrado num PDF
   novo, com a marca da internet quando a janela tem), `pdf_merge` na
   `default` e na `docs` (diálogo de vários arquivos; junta num trabalhador
   próprio e abre o resultado numa janela nova sem arquivo, marcada como
   não salva, onde a ordem se acerta nas miniaturas e "Salvar" pede
   "Salvar como"). Interface: no modo de edição, as miniaturas escolhem
   várias páginas (Ctrl/⌘ alterna, Shift faz o intervalo), arrastam para
   reordenar (linha de destino; a lista rola perto da borda) e têm a barra
   girar à esquerda/direita, mover para cima/baixo (Alt+↑/↓), duplicar,
   excluir (Delete), página em branco depois (do tamanho da anterior),
   inserir de outro PDF antes ou depois e extrair (recusa gravar por cima
   do arquivo da própria janela, `extractOwnFile`); sem escolha, valem para a página
   corrente. A camada de texto, o sumário e a busca são relidos a cada
   versão. "Juntar PDFs…" na tela Documentos e na paleta. Limites: o PDF
   inserido vem inteiro (sem escolher páginas), sem o sumário nem os
   destinos nomeados dele (links por nome param de funcionar); inserir o
   mesmo PDF duas vezes duplica os campos com o mesmo nome (o valor é
   compartilhado); a árvore de nomes não recalcula `/Limits`; "Salvar
   como" sem a proteção (R8) continua fora: PDF cifrado segue recusado com
   `editEncrypted`. Revisão independente: 0 altos, 1 médio (extrair por cima
   do próprio arquivo) e 5 baixos (widget fundido com pai copiado como campo
   irmão, planejador quadrático, cópias sem teto de bytes, inserir só
   depois, fontes do `/DR` do inserido) corrigidos, com teste onde cabe;
   números novos acima do maior objeto lido (o `/Size` pode mentir).
9. [ ] Desempenho e compatibilidade (R30, R31); conferência manual no
   macOS e no Windows.
   Feito até aqui: medição `five_hundred_pages_save_within_limits`
   (`tests/pages.rs`, `--release --ignored`): 500 páginas, 100
   anotações por atualização incremental em 12 ms, reescrita com mover,
   excluir e girar 100 páginas em 24 ms, extrair 250 em 10 ms (Windows,
   2026-11-30). Aviso "Aplicando a alteração…"/"Salvando o PDF…" na barra
   quando passa de 1 s; montagem e gravação já rodam fora da janela.
   `tests/compat.rs` (`--ignored`, `PAPEO_COMPAT_DIR`) grava seis
   arquivos de conferência (todos os tipos de anotação; texto em outros
   alfabetos, cobrir e assinatura; páginas; sumário com página excluída;
   juntado; duas atualizações incrementais). Firefox (pdf.js, sem
   interface) desenhou anotações, conteúdo e páginas como no Papeo.
   Falta: Acrobat Reader, Chrome/Edge (o modo sem interface não desenha
   PDF) e Preview, e a conferência visual e por teclado das tarefas 4–8
   nos dois sistemas.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R3, R9, R10, R12, R23 | testes `tests/edit.rs` (prefixo intacto, cada tipo com `/AP` desenhado, excluir/trocar, cobrir); app e interface nas tarefas 3–4 | — | ok (testes) |
| R20 | texto adicionado legível na posição, em todas as rotações (`added_text_*`); grego, cirílico e latim estendido embutidos e extraíveis, CJK recusado (`tests/stamp.rs`); autoteste: texto em grego e cirílico pela webview e recusa `charset`; conferência visual pendente | — | parcial |
| R17, R19 | `tests/stamp.rs` (traço, nome na Dancing Script extraível e de pé em página girada, imagem com transparência, nenhuma anotação criada, recusas), `tests/pdf-sign.test.mjs` (traço normalizado, carimbo dentro da página com a proporção); autoteste: carimbo do nome pela webview, texto extraível; diálogo sem conferência visual | — | parcial |
| R18 | testes de `pdf_signatures.rs` (cifrado só abre com a chave, itens inválidos descartados, tetos); autoteste: guardar, listar, arquivo sem o nome em claro, excluir apaga o arquivo; ACL recusa a janela principal; "Esqueci o PIN" apaga (código) | — | parcial |
| R2, R4, R6, R28 | autoteste (`pdf_case`): editar/desfazer/refazer pela webview, salvar incremental com prefixo intacto, `changedOnDisk` e `force`, "Salvar como" com `.pdf`, queda do trabalhador refeita com as operações; testes de `EditState`/`Stamp`/`write_file`; botões e atalhos na tarefa 4 | — | parcial (sem interface) |
| R5 | autoteste: fechar com alteração emite `pdf-ask-close` e não fecha; `any_modified` vê o PDF (sair e atualizar); pergunta na interface na tarefa 4 | — | parcial |
| R7 | autoteste: a marca da internet continua depois de salvar; anexo pede `needsSaveAs` (código) | — | parcial |
| R8 | `signed` no `pdf_meta` (teste); cifrado recusado com `editEncrypted`; aviso na tarefa 4, "Salvar como" sem proteção na tarefa 8 | — | parcial |
| R32 | comandos de edição e gravação recusam com o app bloqueado (código; autoteste do bloqueio das janelas da spec 36) | — | parcial |
| R1, R9–R11, R13, R33 | testes `tests/annots.rs` (cada tipo gravado volta igual, em página girada; posição bruta; tipos desconhecidos só excluir), `tests/pdf-annot.test.mjs` (mover, redimensionar, seleção, tela↔página); autoteste: modo de edição desenha um retângulo pela interface e `pdf_annots` o devolve; conferência visual e por teclado pendente | — | parcial |
| R12 | autor pelo comando e pelas Configurações (`clean_author`, teste de `settings.rs`); pergunta da primeira anotação sem conferência na tela | — | parcial |
| R14–R16 | testes `tests/forms.rs` (cada tipo lido com herança e ordem do Tab, página girada, texto/caixa/opção/lista gravados e desenhados, mesmo nome, recusas, achatar igual e com campo sem aparência, `/DR`), `tests/pdf-form.test.mjs`; autoteste: campo preenchido e caixa marcada pela interface, cópia achatada sem campos, recusa no próprio arquivo; conferência visual e por teclado pendente | — | parcial |
| R21, R22 | `tests/retext.rs` (trechos na posição do leitor, recuo do `TJ` como espaço, troca na fonte embutida com o anterior intacto e o resto do conteúdo, troca repetida, junto de outras operações, recusas `charset`/`fontNotEmbedded`/trecho inexistente/quebra de linha, cor de fundo), testes de unidade do leitor de fluxo, `/ToUnicode`, nomes de glifo, `'` e palavras numa linha, `tests/pdf-retext.test.mjs`; autoteste: troca pela webview, recusa, cobrir e escrever por cima; conferência visual pendente | — | parcial |
| R23 | `Cover` em `tests/edit.rs`; ferramenta "Apagar área" com aviso na barra; autoteste cobre pelo comando; conferência visual pendente | — | parcial |
| R24–R27 | `tests/pages.rs` (girar e texto na tela girada, excluir com sumário, links, destinos e nome limpos, primeira página excluída, mover, duplicar com as alterações anteriores, em branco e de outro PDF, extrair e juntar com links do inserido, trechos de texto pela posição, widgets da cópia no mesmo campo e campo da página excluída fora, campos do PDF inserido), testes de unidade do planejador e do giro, `sources_insert_extract_and_merge` no trabalhador, `tests/pdf-pages.test.mjs`; autoteste: girar, duplicar, mover, excluir (recusa sem página), em branco, inserir de outro PDF, extrair, desfazer e "Salvar como" pela webview, e juntar abrindo janela não salva; conferência no navegador (modo de teste, 1280 e 420 px, claro e escuro): escolha com Ctrl/Shift, girar, duplicar, excluir (Delete), mover (Alt+↑/↓ e arrastar, o foco acompanha a página), em branco, inserir, extrair; "Juntar PDFs…" na tela Documentos (960 e 1280 px) e na paleta; falta a janela nativa no Windows e no macOS | 2026-11-30 | parcial |
| R30 | `five_hundred_pages_save_within_limits` (`--release`): incremental 12 ms, reescrita 24 ms em 500 páginas; aviso de andamento acima de 1 s (código) | — | parcial |
| R31 | `tests/compat.rs` gera os arquivos; Firefox desenhou todos os conferidos; Acrobat, Chrome/Edge e Preview pendentes | — | parcial |
| R29 | `tests/security.rs` (`javascript_and_actions_are_ignored`): PDF com JavaScript na abertura, na árvore de nomes, na página, nos campos (teclado, formatação, validação, cálculo) e num botão, e links com JavaScript, Launch, SubmitForm, GoToR, `javascript:` e `file:`; abre, desenha, só o link `https` vira destino, os valores são os gravados e preencher e gravar não dispara o cálculo; `cargo tree -p papeo-pdf` sem crate de rede nem de JavaScript e sem `std::net`/processos no código | — | ok (testes) |
| R25, R26 (revisão 2026-12) | `extract_drops_attachments_scripts_and_open_action_but_keeps_info`: a cópia extraída perde `/Names /EmbeddedFiles` e `/JavaScript`, `/AF`, `/AA` e `/OpenAction` do catálogo (os objetos órfãos saem na poda do `save`), mantém `/Info` e `/Metadata`; girar, mover e excluir no próprio documento não mexem nisso. Limite: só o nível do documento; anexos em anotações (`/FileAttachment`) e ações (`/AA`, JavaScript) de páginas e campos extraídos vão junto. `merge_drops_structure_references_of_imported_pages`: páginas importadas perdem `/StructParents`, `/StructParent` das anotações e `/Tabs /S` (a árvore de estrutura do outro PDF não é importada) | — | ok (testes) |
