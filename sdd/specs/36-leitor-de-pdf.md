# 36 — Leitor de PDF

- **Estado:** implementada (aprovada pelo Ygor em 2026-11-29)
- **Versão:** 0.20.0
- **Relacionadas:** 05 (bloqueio), 06 (arquivos e anexos), 20 (idioma),
  21 (anexos do e-mail na tela), 35 (planilhas: Documentos, recentes,
  "Abrir com", instância única)

## Problema

Para ler um PDF, a pessoa sai do Papeo: baixa o anexo, abre noutro
programa e volta. A visualização de anexo que já existe (Quick Look no Mac,
página do WebView2 no Windows) muda de cara entre os sistemas, não tem
busca nem miniaturas iguais e não abre PDF do disco.

## Fora do escopo

- Anotar, destacar, comentar, preencher formulários ou assinar (o arquivo
  nunca é alterado).
- Editar páginas (girar e salvar, juntar, separar, excluir).
- Executar JavaScript do PDF, abrir anexos embutidos no PDF ou seguir
  ações de lançar programas.
- PDF protegido por senha de abertura (fica para uma próxima versão; o
  Papeo diz o motivo).
- Tornar o Papeo o leitor padrão de PDF.

## Requisitos

- **R1.** O Papeo deve abrir um PDF numa janela própria do leitor, uma por
  arquivo, com o nome do arquivo no título.
- **R2.** O leitor deve mostrar as páginas em rolagem contínua, com zoom
  (aumentar, diminuir, ajustar à largura, ajustar à página, Ctrl/⌘ +
  roda e pinça no trackpad), girar a visualização e ir para uma página
  pelo número.
- **R3.** O leitor deve buscar texto no documento (Ctrl/⌘+F), realçar os
  resultados e ir ao próximo e ao anterior (Enter, Shift+Enter), sem
  diferenciar maiúsculas nem acentos.
- **R4.** O leitor deve ter um painel lateral com miniaturas das páginas e,
  quando o PDF tiver, o sumário (marcadores); clicar leva à página.
- **R5.** A pessoa deve poder selecionar e copiar o texto das páginas.
- **R6.** O leitor deve imprimir (Ctrl/⌘+P) e "Salvar uma cópia" do
  arquivo como ele é.
- **R7.** Quando a pessoa clicar num link do PDF, o Papeo deve ir à página,
  se o link for interno, ou abrir no navegador pelo mesmo caminho dos
  links das contas (spec 06), se for externo; outros esquemas são
  ignorados.
- **R8.** O leitor não deve executar JavaScript do PDF nem acessar a rede;
  fontes e mapas de caracteres vêm do próprio app. O PDF é lido e
  desenhado fora do processo do app: um arquivo malformado que derrube o
  leitor fecha só aquela janela, com aviso, e o resto do Papeo segue.
- **R9.** Quando o PDF reabrir, o leitor deve voltar à página e ao zoom em
  que a pessoa estava (por arquivo do disco, só no computador).
- **R10.** Quando a pessoa usar "Abrir com" ou der duplo clique num `.pdf`
  (com o Papeo registrado), o PDF deve abrir no leitor, pela instância que
  já está rodando, como as planilhas (spec 35 R27, R28). O Papeo deve se
  registrar como opção para `.pdf`, sem tomar o lugar do leitor padrão.
- **R11.** A tela Documentos deve abrir PDFs pelo botão "Abrir", ao soltar
  o arquivo e pelos recentes, que passam a incluir PDFs (spec 35 R30).
- **R12.** Quando a pessoa visualizar um anexo PDF (spec 06, 21), o Papeo
  deve oferecer "Abrir no leitor do Papeo"; a cópia salva a partir daí
  recebe a marca de arquivo vindo da internet (spec 06 R2).
- **R13.** Enquanto o app estiver bloqueado (spec 05), as janelas do leitor
  devem ficar escondidas e nenhum PDF deve abrir; o pedido feito durante
  o bloqueio abre depois do desbloqueio.
- **R14.** Se o arquivo não for um PDF, estiver corrompido, pedir senha ou
  passar de 500 MB, então o Papeo deve dizer o motivo e não deve alterar o
  arquivo.
- **R15.** Um PDF de 500 páginas deve abrir mostrando a primeira página em
  até 2 s e rolar sem travar a interface (as páginas são desenhadas só
  quando ficam visíveis, e as fora da tela são descartadas).
- **R16.** Menus, botões e mensagens do leitor devem seguir o idioma do
  Papeo (spec 20), e o leitor deve seguir o tema do app (o papel das
  páginas fica branco).
- **R17.** Enquanto um PDF estiver aberto, o leitor deve ocupar memória
  proporcional às páginas visíveis, não ao tamanho do documento; ao
  fechar a janela, toda a memória do PDF deve ser devolvida ao sistema.

## Perguntas

- [x] **Escopo:** leitor com recursos (busca, miniaturas, sumário,
  imprimir, salvar cópia), sem anotações (Ygor, 2026-11-29).
- [x] **Entradas:** "Abrir com"/duplo clique, tela Documentos e anexos
  (Ygor, 2026-11-29).
- [x] **Motor:** Rust, o mais leve possível; desenho pelo `hayro`, e a
  camada de texto, a busca e o resto do leitor nossos (Ygor, 2026-11-29).
- [x] **Árabe e hebraico (bidi):** a ordem lógica entra já na primeira
  versão, com `unicode-bidi` (Ygor, 2026-11-29).

## Design

- **Motor (spike de 2026-11-29, fora do repositório):** `hayro` 0.9 (Rust
  puro, MIT/Apache, o renderizador que o Typst adotou) lê e desenha as
  páginas. Medido no Windows, release: abrir 0,2–3 ms; página de texto
  5–9 ms (1x/2x), formulário com imagens 23–75 ms; extrair o texto de 391
  páginas 0,4–0,5 s; pico 15–53 MB; nenhuma falha em 14 arquivos (latim,
  cirílico, chinês, japonês, árabe). Custo no binário: cerca de 4,3 MB com
  as fontes e mapas CJK embutidos (necessários para PDFs sem fonte
  embutida).
- **Nosso (crate `crates/papeo-pdf`, sem Tauri, testável):**
  - extração de texto: um `hayro_interpret::Device` que recolhe cada glifo
    (Unicode, retângulo pelo avanço real da fonte, em pontos com origem no
    topo), agrupa em linhas e palavras e infere espaços; no spike, 25 000
    de 25 000 linhas idênticas ao original. Texto invisível (OCR de
    escaneados) entra; texto fora do recorte da página sai;
  - ordem lógica: cada linha passa pelo algoritmo bidi (`unicode-bidi`),
    então busca e cópia em árabe e hebraico seguem a ordem de leitura;
  - busca: normalização sem acento e sem caixa (`unicode-normalization`),
    resultados com os retângulos, página a página em segundo plano, com
    cancelamento ao mudar a busca (R3);
  - sumário (marcadores) e links das páginas, lidos com `hayro-syntax`
    (R4, R7);
  - páginas desenhadas sob demanda, em faixas de escala (1x, 1,5x, 2x,
    3x) conforme o zoom, com cache pequeno das últimas (R15, R17).
- **Processo separado:** o perfil de release usa `panic = "abort"`, então
  uma falha do desenho num PDF malformado derrubaria o app inteiro. Cada
  janela do leitor tem um processo trabalhador próprio, o mesmo executável
  com `--pdf-worker` (sem webview), que recebe pedidos e devolve páginas e
  texto por `stdin`/`stdout` com mensagens binárias. Fechar a janela
  encerra o processo e devolve toda a memória (R17); se o processo cair, a
  janela mostra o aviso (R8). O trabalhador não abre arquivos por conta
  própria: recebe os bytes do PDF do app. Um PDF pequeno pode pedir trabalho
  ou memória enormes (formulários aninhados, conteúdo repetido), então o
  trabalhador roda com teto de memória do sistema (Windows: Job Object
  com `JOB_OBJECT_LIMIT_PROCESS_MEMORY`; macOS: o app vigia a memória do
  processo e o encerra) e cada pedido tem prazo: passou do prazo, o app
  encerra o trabalhador e a janela avisa. O app confere o tamanho do
  arquivo pelo metadado antes de lê-lo (R14). O crate também limita
  glifos por página, itens e bytes do sumário e nós da árvore de nomes.
- **Entrega à janela:** imagens das páginas pelo protocolo próprio
  `papeo-pdf` (`<base>/<rótulo>/<página>/<escala>.png`, base
  `http://papeo-pdf.localhost` no Windows e `papeo-pdf://localhost` no
  macOS; PNG com compressão rápida, `no-store`: a página não fica no
  disco do perfil da webview); só responde à própria janela do leitor.
  A escala vem de faixas fixas (0,5–4) e cai para a maior que caiba no
  teto de pixels em páginas enormes. A interface só pede a imagem quando
  a rolagem ou o zoom param um instante, e o app recusa (503, a interface
  tenta de novo) acima de 12 pedidos na fila do trabalhador. Texto da página em JSON (palavras e
  retângulos) por comando. A interface põe as páginas em `<img>` com a
  camada de texto transparente por cima (seleção e cópia nativas, R5) e
  os realces da busca.
- **Módulos do app:**
  - `src-tauri/src/pdf.rs`: janelas `pdf-<n>`, registro com lock próprio
    (rótulo → caminho ou anexo, marca de internet, processo), abrir
    (diálogo, caminho, anexo), protocolo de imagens, salvar cópia,
    imprimir, esconder no bloqueio. Segue o modelo de `sheets.rs`.
  - Pedidos do sistema: `sheets::open_requested` despacha pela extensão
    (`.xlsx`/`.csv` → planilha, `.pdf` → leitor), com a mesma fila do
    bloqueio; `files_in_args` aceita `.pdf`.
  - Documentos: `docs.rs` (recentes com o tipo) e `Documents.svelte`
    ("Abrir PDF", soltar `.pdf`, recente abre pelo tipo).
  - Anexos: `attachment.rs` e a barra de anexo ganham "Abrir no leitor do
    Papeo" para `.pdf` (`attachment_pdf`).
  - Interface: raiz `Pdf.svelte` (`__PAPEO_VIEW = 'pdf'`) e
    `src/lib/pdf/*` (barra, painel lateral, busca, camada de texto).
- **Imprimir (R6):** a janela monta uma visão de impressão com as páginas
  em 150 dpi e chama a impressão da webview; acima de 300 páginas, avisa
  que pode demorar.
- **Dados persistidos:** `pdf-positions.json` na pasta de configuração:
  mapa caminho → `{page, zoom, at}`, no máximo 200 (os mais antigos saem),
  gravado por troca atômica; ilegível vira vazio; fora do backup e da
  sincronização; apagado por "Esqueci o PIN" junto com os recentes (R9).
- **Comandos e permissões:** capability nova `pdf` (janelas `pdf-*`):
  `pdf_meta`, `pdf_text`, `pdf_find`, `pdf_outline`, `pdf_links`,
  `pdf_save_copy`, `pdf_print`, `pdf_position`, `pdf_open_link` (só
  `http`/`https`/`mailto`), `pdf_close`. Na `default`: `pdf_open(path?)`.
  Na `attachment`: `attachment_pdf`. Nenhum comando recebe caminho da
  janela do leitor; o backend identifica o arquivo pelo rótulo. `api.ts`,
  `devMock.ts` e um mock do leitor para `pnpm dev`.
- **Concorrência:** leitura do arquivo, criação da janela e conversa com o
  trabalhador fora da thread principal; registro com lock próprio, nunca
  junto do `AppState::lock()`.
- **Segurança e privacidade:** a janela do leitor só carrega a interface
  local; nenhum script do PDF roda (o `hayro` não executa JavaScript); sem
  rede; links externos só pelo caminho das contas; o trabalhador não tem
  webview nem acesso a comandos. A CSP só ganha o esquema `papeo-pdf:` em
  `img-src`.
- **Plataformas:** "Abrir com": `.pdf` entra nos ganchos NSIS
  (`Papeo.pdf`) e no `CFBundleDocumentTypes` (`com.adobe.pdf`, Alternate).
  Imprimir: diálogo do sistema pela webview nos dois.
- **Dependências novas:** `hayro` 0.9 (com `hayro-interpret` e
  `hayro-syntax`), `unicode-normalization` e `unicode-bidi`; nenhuma de JavaScript.
- **Limitações conhecidas da primeira versão:** colunas lado a lado podem
  sair na mesma linha ao copiar; texto vertical (japonês) e girado com
  seleção aproximada; PDF sem mapa de Unicode não é pesquisável.

## Tarefas

1. [x] Crate `papeo-pdf`: abrir, desenhar, extrair texto, buscar, sumário
   e links, com testes sobre PDFs gerados nos testes (R3–R5, R7, R14).
   53 testes; revisão independente: 3 altos (sumário e árvore de nomes
   sem teto, glifos sem teto), 3 médios (esquemas de link, memória do
   hayro na busca, marca-d'água girada) e baixos corrigidos com teste.
2. [x] Trabalhador `--pdf-worker`, protocolo de imagens, `pdf.rs`,
   capability `pdf`, `Pdf.svelte` com rolagem, zoom e girar (R1, R2, R8,
   R16, R17) — teste: unidade do protocolo; autoteste abre um PDF.
   Janelas do leitor seguem tema, proteção de tela, idioma, bloqueio e
   "app à vista" das planilhas. Revisão independente: 3 médios (cache das
   imagens entre execuções, fila de desenho sem limite, escala acima do
   teto de pixels) e baixos corrigidos; ficam a classificação de
   falta de memória no Windows pelo pico (pode dizer "parou") e a ordem
   dos eventos de foco no bloqueio automático, herdada das planilhas.
3. [x] Interface de busca, miniaturas, sumário, seleção, links (R3–R5,
   R7). Busca em lotes de 25 páginas pedidos pela interface (consulta nova
   ou fechar cancela; lote para em 2 000 resultados ou 6 s; a interface
   para em 5 000); camada de texto com até 20 000 palavras por página;
   links externos relidos pelo app e abertos como os das contas. Revisão
   independente: 2 médios (lote de busca podia estourar o prazo e derrubar
   o trabalhador; texto sem teto) e 5 baixos corrigidos; fica o `mailto:`
   com parâmetros, como nas contas.
   Depois: as miniaturas giram com o documento (`thumbSize(p, rot)`: caixa
   girada, imagem girada dentro dela, como na página).
4. [x] Imprimir, salvar cópia, posição por arquivo (R6, R9). Imprimir:
   visão com todas as páginas (escala 2, 1,5 acima de 300 páginas, dentro
   do teto de pixels), carregadas 3 de cada vez com progresso e Cancelar,
   e a impressão da webview; some no `afterprint` ou na próxima ação da
   pessoa na janela (o macOS pode não mandar `afterprint`).
   Salvar uma cópia: diálogo do sistema, cópia por temporário e troca;
   `.pdf` acrescentado não troca arquivo que o diálogo não confirmou.
   Posição: página do topo e zoom, gravados só depois de a pessoa sair do
   ponto de abertura (voltar a ele também grava).
   Revisão independente: 2 médios (posição que avançava a cada
   reabertura; visão de impressão sem limpeza no macOS) e 4 baixos
   corrigidos; "Esqueci o PIN" não fecha as janelas abertas (igual às
   planilhas).
5. [x] Entradas: Documentos e recentes, "Abrir com" (NSIS, plist), pedido
   do sistema e bloqueio (R10, R11, R13). `pdf_open` (diálogo ou caminho)
   na janela principal e na camada Documentos; soltar `.pdf`; recentes com
   o tipo (`kind`); "Abrir PDF…" também na paleta de comandos; o pedido
   do sistema despacha pela extensão (`sheets::open_document`), com a fila
   do bloqueio. NSIS `Papeo.pdf` e plist `com.adobe.pdf` (Viewer,
   Alternate), sem tomar o lugar do leitor padrão.
6. [x] Anexos: "Abrir no leitor do Papeo" e marca de internet (R12).
   `attachment_pdf` (capability `attachment`) lê o temporário como o
   "Editar no Papeo" da planilha, fecha a visualização e abre o leitor com
   os bytes na memória (`Entry.attachment`): fora dos recentes e da
   posição. "Salvar uma cópia" grava esses bytes, na pasta de downloads
   por padrão, com a marca de internet (`mailbox::mark_downloaded`).
   "Esqueci o PIN" fecha os leitores de anexo (`pdf::close_attachments`);
   anexo que termina de abrir com o app já bloqueado é descartado.
   PDF grande demais tem código próprio (`pdfTooLarge`). Aceitos sem
   mudança: a corrida entre bloquear e "Abrir no leitor" é a mesma do
   "Editar no Papeo" (o leitor esconde no bloqueio); cópia em volume sem
   fluxos alternativos (FAT32) fica sem a marca, como na spec 06; os
   bytes ficam duplicados por instantes ao entregar ao trabalhador.
7. [x] Desempenho com 500 páginas (R15, R17), idioma e temas (R16);
   autoteste e conferência manual no macOS e no Windows. Windows feito:
   teste `five_hundred_pages_first_page_within_two_seconds` (ignorado por
   padrão; `cargo test -p papeo-pdf --release -- --ignored`) e caso
   `pdf_long_case` no autoteste; idioma e tema já seguiam o app (janela
   criada com o tema da aparência, trocas de aparência e de idioma chegam
   às janelas `pdf-*`; papel sempre branco). macOS: gates e autoteste
   passando (`42114d9`). Conferência manual feita no Windows e no macOS.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R2 | `Pdf.svelte`: rolagem virtual, zoom, girar, ir para página (`pnpm check`/`build`); conferência visual pendente | ok | ok |
| R3, R4, R5, R7 | autoteste: texto, busca (resultado com retângulo, consulta longa recusada), sumário, links e link externo pela janela; a principal não alcança os comandos. Interface por `pnpm check`/`build`; conferência visual pendente | ok | ok |
| R6, R9 | autoteste: posição gravada volta no `pdf_meta`, zoom fora da faixa recusado, cópia salva igual ao original; testes de unidade de `pdf_positions` e `copy_file`. Impressão real (Windows e macOS) e restauração na tela: conferência manual pendente | ok | ok |
| R10, R11, R13 | autoteste: PDF pedido pelo sistema com o app bloqueado espera e abre no desbloqueio, e entra nos recentes como `pdf`. "Abrir com" no Explorer/Finder e o botão/soltar na tela: conferência manual pendente | ok | ok |
| R12 | autoteste: anexo baixado de uma conta → "Abrir no leitor" fecha a visualização e abre o leitor; "Salvar uma cópia" grava os bytes iguais com `ZoneId=3`; `close_attachments` fecha o leitor do anexo (o autoteste não prova que um leitor de arquivo aberto ao mesmo tempo sobrevive). Botão na barra: conferência visual pendente | ok | ok |
| R8 | autoteste: queda do trabalhador → `pdf-worker-failed` na janela, app segue | ok (autoteste) | ok (autoteste) |
| R17 | autoteste: fechar a janela encerra o processo trabalhador; PDF de 500 páginas percorrido (140 páginas) com o trabalhador de 37 MB para 38 MB (teto do caso: +64 MB). Interface: só as páginas visíveis montadas, cache de dados por página limitado | ok (autoteste) | ok (autoteste) |
| R15 | release: 500 páginas A4 com texto abrem e desenham a 1ª página em 14–19 ms (meta 2 s); busca nas 500 em 0,8 s. Autoteste (depuração) abre e desenha em 0,3 s. Rolagem na tela: conferência manual pendente | ok | ok |
| R16 | código: janela com o tema da aparência e `set_theme`/idioma aplicados às janelas `pdf-*` (`commands.rs`); catálogo en cobre os textos do leitor; papel branco fixo. Conferência visual nos temas pendente | ok | ok |
| R14 | testes do `papeo-pdf`: não é PDF, corrompido, com senha, página grande demais (`rejects_what_is_not_a_pdf`, `header_only_or_garbage_after_header_is_corrupt`, cifrado, `TooLarge`); `open_error` mapeia para os códigos da interface (`pdfTooLarge` com texto próprio); o app só lê o arquivo | ok (testes) | ok (testes) |

Conferência manual no Windows (2026-11-29, Ygor, instalador da branch (número 0.19.0; código da 0.20.0) de `d6e5b4a`): "Abrir com" sem trocar o leitor padrão, leitura de PDF real (rolagem, zoom, girar, miniaturas, sumário), seleção e cópia, impressão do sistema, salvar cópia e voltar onde parou, anexo de e-mail no leitor e troca de tema: tudo certo. Conferência manual no macOS (2026-11-29, Ygor, pacote da branch (número 0.19.0; código da 0.20.0) de `48dd857`, Apple Silicon): o mesmo roteiro, com "Abrir com" pelo Finder sem trocar o Preview: tudo certo.

Matriz visual com o mock de desenvolvimento (Vite, `#pdf`, `?pdf#attachment`, `#attachment`; navegador da prévia, `907b9dd`): 1280x800 e 520x700, claro e escuro, português e inglês. Conferidos: barra completa (cabe em 520, título truncado), papel branco no escuro, painel com miniaturas e sumário, girar com miniaturas acompanhando (caixa girada, imagem centralizada), busca com contador, realce do atual e Esc, End/Home/PageDown, foco visível, "Ir para a página", preparo da impressão com progresso e Cancelar, textos todos em inglês, barra do anexo PDF com "Abrir no leitor do Papeo" (sem erro ao clicar) e barra da planilha sem regressão. Não coberto pela matriz: desenho real do hayro, seleção/cópia nativa, impressão do sistema (o mock chama `window.print()`), "Abrir com".

macOS (HEAD `42114d9`, MacBook): gates 1–10 com saída 0, autoteste nativo com 27 casos ok (sem a marca de quarentena da cópia, que o autoteste só confere no Windows); 500 páginas em release: 1ª página em 14,5 ms, busca em 0,45 s; trabalhador 30 → 33 MB após 140 páginas.
