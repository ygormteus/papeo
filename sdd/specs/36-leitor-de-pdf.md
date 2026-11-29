# 36 — Leitor de PDF

- **Estado:** proposta
- **Versão:** —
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
  fontes e mapas de caracteres vêm do próprio app.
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

## Perguntas

- [x] **Escopo:** leitor com recursos (busca, miniaturas, sumário,
  imprimir, salvar cópia), sem anotações (Ygor, 2026-11-29).
- [x] **Entradas:** "Abrir com"/duplo clique, tela Documentos e anexos
  (Ygor, 2026-11-29).

## Design

- **Motor:** `pdfjs-dist` (Mozilla pdf.js, Apache-2.0), empacotado no app
  (sem CDN): `PDFViewer`, `PDFLinkService`, `PDFFindController` e
  `EventBus` de `pdfjs-dist/web/pdf_viewer.mjs` dão rolagem, camada de
  texto (R5), busca (R3) e links (R7). `isEvalSupported: false`,
  `enableScripting` desligado, sem `annotationEditor`, `standardFontDataUrl`
  e `cMapUrl` apontando para cópias em `public/pdfjs/` (R8). Miniaturas
  desenhadas pela própria interface com `page.render` em escala pequena,
  só as visíveis (R4, R15). Mesmo comportamento no Mac e no Windows, por
  isso não se usa o visualizador do sistema.
- **Módulos:**
  - `src-tauri/src/pdf.rs`: janelas `pdf-<n>`, registro com lock próprio
    (rótulo → caminho ou bytes do anexo, marca de internet), abrir
    (diálogo, caminho, anexo), entregar os bytes à janela, salvar cópia,
    imprimir (`Webview::print`), esconder no bloqueio, pedidos durante o
    bloqueio. Segue o modelo de `sheets.rs`.
  - Pedidos do sistema: `sheets::open_requested` passa a despachar pela
    extensão (`.xlsx`/`.csv` → planilha, `.pdf` → leitor) e a fila do
    bloqueio vale para os dois; `files_in_args` aceita `.pdf`.
  - Documentos: `docs.rs` (recentes com qualquer arquivo aberto pelo
    Papeo) e `Documents.svelte` (botão "Abrir PDF", soltar `.pdf`, recente
    abre pelo tipo).
  - Anexos: `attachment.rs` e a barra de anexo ganham "Abrir no leitor do
    Papeo" para `.pdf` (`attachment_pdf`).
  - Interface: raiz `Pdf.svelte` (`__PAPEO_VIEW = 'pdf'`) e
    `src/lib/pdf/*` (barra, painel lateral, busca).
- **Dados persistidos:** `pdf-positions.json` na pasta de configuração:
  mapa caminho → `{page, zoom, at}`, no máximo 200 (os mais antigos saem),
  gravado por troca atômica; ilegível vira vazio; fora do backup e da
  sincronização; apagado por "Esqueci o PIN" junto com os recentes (R9).
- **Comandos e permissões:** capability nova `pdf` (janelas `pdf-*`):
  `pdf_meta`, `pdf_data` (bytes por `tauri::ipc::Response`, sem base64),
  `pdf_save_copy`, `pdf_print`, `pdf_position`, `pdf_open_link` (só
  `http`/`https`/`mailto`), `pdf_close`. Na `default`: `pdf_open(path?)`.
  Na `attachment`: `attachment_pdf`. Nenhum comando recebe caminho da
  janela do leitor; o backend identifica o arquivo pelo rótulo. `api.ts`,
  `devMock.ts` e um mock do leitor para `pnpm dev`.
- **Concorrência:** leitura do arquivo e criação da janela fora da thread
  principal (`spawn_blocking`), registro com lock próprio, nunca junto do
  `AppState::lock()`.
- **Segurança e privacidade:** a janela do leitor só carrega a interface
  local; o pdf.js roda com o worker do próprio app; sem scripts do PDF,
  sem rede, links externos só pelo caminho das contas. CSP: `worker-src
  'self'` e `script-src 'self' 'wasm-unsafe-eval'` (decodificadores de
  imagem em WebAssembly do pdf.js) — conferir que só a janela do leitor
  precisa disso, senão vale para todas as janelas locais.
- **Plataformas:** "Abrir com": `.pdf` entra nos ganchos NSIS
  (`Papeo.pdf`) e no `CFBundleDocumentTypes` (`com.adobe.pdf`, Alternate).
  Imprimir: diálogo do sistema pela webview nos dois.
- **Dependência nova:** `pdfjs-dist` (versão fixa, cópia de `cmaps` e
  `standard_fonts` para `public/pdfjs/` no build). Cerca de 2–3 MB no
  pacote.

## Tarefas

1. [ ] Motor e janela: `pdf.rs`, capability `pdf`, `pdf_open`/`pdf_data`,
   `Pdf.svelte` com rolagem, zoom e girar (R1, R2, R8, R14, R16) — teste:
   unidade do registro e do tipo de arquivo; mock no navegador; autoteste
   abre um PDF.
2. [ ] Busca, miniaturas, sumário, seleção de texto, links (R3–R5, R7).
3. [ ] Imprimir, salvar cópia, posição por arquivo (R6, R9).
4. [ ] Entradas: Documentos e recentes, "Abrir com" (NSIS, plist), pedido
   do sistema e bloqueio (R10, R11, R13).
5. [ ] Anexos: "Abrir no leitor do Papeo" e marca de internet (R12).
6. [ ] Desempenho com 500 páginas (R15), idioma e temas (R16); autoteste e
   conferência manual no macOS e no Windows.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1–R16 | não verificado | — | — |
