# 46 — PDF protegido por senha

- **Estado:** implementada (conferência no app nativo pendente)
- **Versão:** 0.23.0
- **Relacionadas:** 05 (bloqueio), 06 (anexos), 20 (idioma), 36 (leitor de
  PDF), 37 (editor de PDF)

## Problema

Hoje o Papeo recusa o PDF que pede senha de abertura (spec 36 R14: erro
`encrypted`, "O PDF escolhido é protegido por senha") e, no PDF com só
senha de dono, o leitor abre mas o editor recusa tudo com `editEncrypted`
(spec 37, tarefa 8: "Salvar como" sem a proteção ficou pendente). Quem
recebe contrato, extrato ou laudo protegido precisa sair do Papeo para
ler, anotar ou preencher, e não consegue guardar o resultado protegido nem
proteger um PDF seu.

## Fora do escopo

- Quebrar, adivinhar ou "recuperar" senha (sem força bruta, sem lista de
  senhas).
- Lembrar a senha entre aberturas (no cofre do sistema, Touch ID, Windows
  Hello): a senha vale só enquanto a janela existe.
- Criptografia por certificado (`/Filter` que não seja `Standard`, PDF com
  chave pública) e DRM de terceiros (Adobe LiveCycle, etc.).
- Assinatura digital nova ou refeita (spec 37 já deixa fora); aqui só se
  trata o que acontece com a assinatura que o arquivo já tem.
- Proteger PDF de dentro da tela Documentos sem abri-lo (só pelo
  "Salvar como" da janela).
- Remover a proteção de um PDF sem a senha dele.

## Requisitos

### Abrir e ler

- **R1.** Quando a pessoa abrir um PDF que pede senha de abertura (por
  "Abrir com", Documentos, recentes ou anexo), o Papeo deve abrir a janela
  do leitor num estado bloqueado, com um campo de senha e sem mostrar
  página nem miniatura, em vez de recusar o arquivo.
- **R2.** Quando a senha de abertura estiver certa, o leitor deve mostrar o
  documento como na spec 36, sem pedir a senha de novo enquanto a janela
  existir (inclusive depois de o processo trabalhador cair e ser refeito).
- **R3.** Se a senha estiver errada, então o Papeo deve dizer "senha
  incorreta", manter o campo à mão e não mostrar nada do documento; cada
  tentativa só começa depois de a anterior terminar.
- **R4.** Quando a pessoa cancelar ou fechar a janela bloqueada, o Papeo
  deve fechá-la sem alterar o arquivo.
- **R5.** O PDF com senha só de dono (sem senha de abertura) deve abrir sem
  pedir nada, como hoje.
- **R6.** O Papeo deve abrir PDF cifrado com RC4 de 40 e 128 bits (V1 e V2),
  AES-128 (V4) e AES-256 (V5, revisões 5 e 6). Se o arquivo usar outro
  filtro ou outro algoritmo, então o Papeo deve dizer que não suporta
  aquela proteção (código `encryptedUnsupported`), em vez de "corrompido".
- **R7.** O Papeo deve aceitar senha com acentos conforme o algoritmo do
  arquivo: Latin-1/PDFDocEncoding nas revisões 2 a 4 e UTF-8 (com a
  normalização do PDF 2.0) nas revisões 5 e 6.

### Permissões do PDF

- **R8.** Quando o PDF for aberto só com a senha de abertura (não de dono),
  o Papeo deve respeitar as permissões do arquivo (`/P`): sem "imprimir",
  o leitor não imprime; sem "copiar", a camada de texto não seleciona nem
  copia; no modo de edição, as ferramentas ficam desativadas, cada uma
  dizendo o motivo, conforme o bit que a libera (anotar, preencher
  formulário, montar páginas, modificar texto e assinatura).
- **R9.** Quando a pessoa digitar a senha de dono (na abertura ou por
  "Desbloquear permissões…" na barra), o Papeo deve liberar impressão,
  cópia e edição. "Salvar uma cópia" (spec 36 R6) fica sempre liberado, pois
  copia o arquivo como está, ainda protegido.

### Editar e salvar

- **R10.** O editor deve aceitar PDF cifrado aberto com a senha certa, com
  todas as operações da spec 37 que as permissões deixarem (R8, R9).
- **R11.** Quando a pessoa salvar (Ctrl/⌘+S) um PDF cifrado, o Papeo deve
  gravar mantendo a proteção original: o mesmo algoritmo, as mesmas senhas
  (que continuam valendo) e as mesmas permissões; o arquivo gravado deve
  abrir com a mesma senha. Nas alterações que permitem atualização
  incremental (spec 37 R3), os bytes originais ficam iguais.
- **R12.** Se o Papeo não conseguir manter a proteção ao gravar (por exemplo,
  alteração de páginas num arquivo cuja senha de dono é desconhecida, ou
  algoritmo que o gravador não refaz), então o Papeo deve recusar "Salvar",
  dizer o motivo e oferecer "Salvar como"; nunca deve gravar sem proteção
  sem a pessoa pedir.
- **R13.** Todo PDF cifrado gravado deve ser relido com a senha antes da
  troca atômica; se não abrir, perder páginas ou não aceitar a senha, então
  o Papeo deve recusar a gravação e deixar o arquivo do disco como estava
  (spec 37 R28).
- **R14.** O PDF de anexo cifrado deve abrir pelo mesmo pedido de senha e,
  ao editar, salvar deve pedir "Salvar como", com a marca de arquivo vindo da
  internet (spec 37 R7).

### "Salvar como" e proteção nova

- **R15.** O "Salvar como" (e "Extrair páginas" e "Salvar como achatado")
  deve oferecer a proteção da cópia: "Manter a proteção do original"
  (padrão, quando havia), "Sem proteção" e "Proteger com senha…".
- **R16.** Em "Proteger com senha…", o Papeo deve pedir a senha de abertura
  (opcional) e a de dono, cada uma digitada duas vezes, com "mostrar", e as
  permissões que ficam liberadas (imprimir, imprimir em alta qualidade,
  copiar texto, anotar e preencher, modificar, montar páginas), e gravar
  sempre com AES-256 (V5, revisão 6), nunca com RC4. Se alguma permissão for
  restringida, então a senha de dono é obrigatória e diferente da de
  abertura.
- **R17.** O Papeo deve dizer, antes de gravar com senha nova, que a senha
  não pode ser recuperada se for esquecida.
- **R18.** Quando a pessoa escolher "Sem proteção" num PDF protegido, o
  Papeo deve pedir confirmação explícita e só deve permitir se o documento
  estiver liberado com a senha de dono (R9); aberto só como usuário com
  permissões restritas, a opção fica desativada com o motivo.
- **R19.** Depois de "Salvar como", a janela passa a editar o arquivo novo e
  a proteção escolhida passa a ser a do documento (R11).
- **R20.** "Inserir de outro PDF" e "Juntar PDFs…" devem pedir a senha de
  cada PDF cifrado escolhido; o resultado segue a escolha do R15 (juntar:
  sem proteção por padrão).

### Assinatura digital existente

- **R21.** Quando o PDF cifrado tiver assinatura digital, o aviso da spec 37
  R8 deve valer. Gravar por atualização incremental deixa a revisão assinada
  com os mesmos bytes; reescrever o arquivo (páginas) ou tirar a proteção
  muda os bytes, e o aviso deve dizer que a assinatura deixa de valer. O
  Papeo nunca deve remover, refazer ou "consertar" assinatura.

### Segredos, segurança e desempenho

- **R22.** A senha (de abertura, de dono ou nova) nunca deve ser gravada em
  disco (nem em `pdf-positions.json`, recentes, backup, sincronização,
  autoteste ou arquivos temporários), nunca deve ir para argumento de
  linha de comando nem variável de ambiente, e nunca deve aparecer em log,
  mensagem de erro ou saída de depuração (`Debug` redigido).
- **R23.** O Papeo deve guardar a senha só na memória (app e processo
  trabalhador), zerá-la ao fechar a janela e, no que o Rust controla, ao
  encerrar o trabalhador.
- **R24.** Enquanto o app estiver bloqueado (spec 05), a janela deve ficar
  escondida; ao bloquear, o que foi digitado e não confirmado nos campos de
  senha deve ser apagado; comandos de senha devem ser recusados.
- **R25.** A verificação da senha e a leitura do PDF cifrado devem rodar no
  trabalhador (spec 36), com prazo e teto de memória; a derivação das
  revisões 5 e 6 (lenta de propósito) não deve travar a interface.
- **R26.** Se o trabalhador cair durante a abertura com senha, então o
  Papeo deve mostrar o aviso de leitor parado (spec 36 R8) e pedir a senha
  de novo só se a janela ainda não tinha desbloqueado o documento.
- **R27.** Menus, rótulos, erros e avisos do pedido de senha e da proteção
  devem seguir o idioma (pt e en) e o tema, e funcionar por teclado (Enter
  confirma, Esc cancela, foco no campo, rótulos acessíveis).
- **R28.** O PDF gravado com proteção deve abrir, pedindo a senha certa, no
  Acrobat Reader, no Preview, no Chrome/Edge e no Firefox, e no leitor do
  Papeo.

## Perguntas

Respondidas pelo Ygor em 2026-12-02: valem as recomendações, salvo
decisão anotada no item.

- [x] **Onde pedir a senha.** Janela do leitor aberta e bloqueada (R1) ou
  diálogo na janela principal antes de abrir? Recomendado: janela do leitor
  bloqueada, porque "Abrir com" e o duplo clique não têm janela principal à
  vista e o arquivo já fica no trabalhador sem ser lido de novo.
- [x] **Respeitar as permissões num leitor local (R8).** O arquivo é da
  pessoa, mas o autor pediu "não imprimir/copiar". Recomendado: respeitar
  quando aberto só como usuário, com a mensagem clara e "Desbloquear
  permissões…" (R9) para quem tem a senha de dono; é o que Acrobat e Preview
  fazem.
- [x] **Algoritmo ao proteger (R16).** Só AES-256 revisão 6, ou também
  AES-128 por compatibilidade? Recomendado: só AES-256 R6 (padrão do PDF
  2.0, suportado pelos leitores atuais; RC4 está obsoleto).
- [x] **Salvar de arquivo com RC4.** Manter o RC4 ao gravar (R11) ou
  atualizar para AES-256? Recomendado: manter em "Salvar" (não mexer no que
  a pessoa não pediu) e oferecer "Atualizar para AES-256" já marcado em
  "Salvar como".
- [x] **Tirar a proteção (R18).** Só com a senha de dono? Recomendado: sim;
  respeita quem restringiu o arquivo e evita que a senha de abertura sirva
  para "lavar" o PDF.
- [x] **Senha de dono obrigatória ao restringir (R16).** Alternativa: gerar
  uma senha de dono aleatória e descartá-la. Recomendado: exigir, para a
  pessoa não ficar sem como mudar as permissões depois.
- [x] **Força da senha.** Mínimo de caracteres? Recomendado: sem mínimo
  além de não vazio, com aviso discreto abaixo de 8 e o aviso de que não há
  recuperação (R17).
- [x] **Extrair, achatar e juntar (R15, R20).** Padrão de saída: igual ao
  original ou sem proteção? Recomendado: extrair e achatar mantêm a
  proteção (o conteúdo protegido não escapa por descuido); juntar começa
  sem proteção e oferece proteger.
- [x] **Tentativas erradas (R3).** Limitar ou atrasar? Recomendado: sem
  limite e sem atraso artificial (o arquivo está no computador de quem
  digita; o custo da derivação das revisões 5 e 6 já basta).
- [x] **Viabilidade do `lopdf` (Design).** Se o spike da tarefa 1 mostrar
  que o `lopdf` 0.47 não regrava a proteção de algum algoritmo, aceita-se
  suportar só alguns na gravação (R12) e recusar "Salvar" nos demais?
  Recomendado: sim, com "Salvar como" funcionando em todos.
  Resultado do spike: não foi preciso; os quatro algoritmos mantêm a
  proteção ao gravar (`work/spike-pdf-senha/RESULTADOS.md`).
- [x] **Fontes protegidas de "Inserir" e "Juntar" (decisão nova, tomada na
  implementação; R20).** Inserir as páginas de um PDF aberto só com a senha
  de abertura copiaria o conteúdo que o autor restringiu. Decidido: a fonte
  precisa permitir copiar e montar páginas (ou ser liberada com a senha de
  dono, digitada no mesmo pedido); senão `permCopy`/`permAssemble` com o
  motivo. O resultado de "Juntar" abre sem proteção (R20) e a proteção se
  escolhe no "Salvar como".
- [x] **Histórico depois de "Salvar como" com outra proteção (decisão nova;
  R19).** Trocar a proteção refaz o trabalhador com o arquivo novo e a
  senha nova; o desfazer volta a começar ali (as operações antigas eram
  sobre o arquivo de antes). Só conta como troca o que muda de fato:
  "Sem proteção" num PDF sem proteção, "Manter" e "Atualizar" de um
  AES-256 gravam sem refazer o trabalhador, e o desfazer e as fontes de
  "Inserir" continuam (spec 37; `Protect::changes`).
- [x] **Revisão crítica do PR #18 (2026-12-02).**
  - Bloquear o app enquanto a senha de abertura é conferida não desfaz a
    abertura: a entrada da janela registra páginas, proteção e senha mesmo
    assim (a janela está escondida, R24), para não ficar em desacordo com o
    trabalhador.
  - "Atualizar para AES-256" tira a senha de abertura do `/O` em
    PDFDocEncoding (não Latin-1) e confere que ela abre o ORIGINAL antes de
    gravar. Se não abrir (byte sem caractere), ou se a de dono for igual à
    de abertura com restrições, a opção não aparece: o diálogo diz o motivo
    e a proteção fica como está (`Protection.upgradeBlocked`; erros
    `upgradePassword`/`upgradeSamePassword` se chegar ao gravador).
  - Com o `startxref` errado, a leitura barata do último trailer não acha o
    `/Encrypt`: com senha, o `lopdf` (que refaz a tabela) decide; sem senha,
    quando o arquivo cita `/Encrypt`, o `lopdf` confere se é cifrado (a
    proteção não sai como "nenhuma") e se pede senha (o pedido aparece em
    vez de "corrompido").
  - "Juntar" com arquivo que pedia senha: o "Salvar como" do resultado
    avisa e já vem em "Proteger com senha…" (sugestão; dá para trocar).
  - O pedido de senha do "Juntar" tem geração: cancelar, bloquear o app ou
    começar outro "Juntar" invalida o que estiver em andamento, que não
    guarda as senhas de volta; a senha que chega sem pedido à espera recebe
    `mergeExpired`.
  - Ao bloquear, o diálogo de proteção apaga as quatro senhas digitadas; na
    janela principal e na tela Documentos (à vista atrás do bloqueio) o
    pedido de senha fecha, sem deixar o nome do arquivo. Na janela do
    leitor, escondida, o pedido fica aberto e vazio (cancelar fecharia o
    documento).
- [x] **Copiar sem permissão (decisão nova; R8).** A camada de texto continua
  servindo à busca; sem "copiar" ela deixa de selecionar e o copiar/recortar
  é bloqueado na janela (com o motivo), salvo durante a marcação de texto do
  editor quando "anotar" é permitido. Imprimir é recusado também no backend
  (`pdf_print`).

## Design

- **Estado atual (conferido no código):**
  - `crates/papeo-pdf/src/document.rs`, `Document::open_with_limit`, chama
    `hayro::hayro_syntax::Pdf::new(bytes)`, que equivale a
    `new_with_password(bytes, "")`; `PasswordProtected` vira
    `Error::Encrypted` e outras falhas de criptografia (inclusive
    `UnsupportedAlgorithm`) viram `Error::Corrupt("encryption: …")`.
    `hayro-syntax` 0.9 já traz `Pdf::new_with_password` e decifra RC4,
    AES-128 e AES-256 (`crypto/mod.rs`: V1, V2, V4, V5/R5, R6).
  - `crates/papeo-pdf/src/edit/mod.rs` (`start`, ~l. 1010) e
    `edit/pages.rs` (`load`, ~l. 309) recusam com `EditError::Encrypted`
    quando o `lopdf` vê `/Encrypt`; o teste
    `refuses_encrypted_documents` (`tests/edit.rs`) usa
    `tests/fixtures/owner-password.pdf` (AES-128 só com senha de dono, gerado
    pelo qpdf), que o leitor abre sem senha.
  - `lopdf` 0.47 (`default-features = false`, `Cargo.toml` do `papeo-pdf`)
    traz `Document::load_mem_with_password`, `authenticate_*_password`,
    `decrypt`, `encrypt(&EncryptionState)`, `EncryptionVersion::{V1, V2,
    V4, V5}` e `Permissions`. Na atualização incremental
    (`IncrementalDocument::save`, `writer.rs`) ele re-cifra só os objetos
    novos com o `encryption_state` do documento anterior e exige que ele
    esteja decifrado (`check_incremental_save_supported`). Defeitos
    registrados na spec 37: #574, #608, #623 (criptografia).
  - `src-tauri/src/pdf.rs`: `start` abre o trabalhador com
    `Request::Open` e devolve o erro (`open_error`: `encrypted`); o
    trabalhador refaz o documento a cada `Request::Edit` com
    `Document::open(bytes montados)` (`pdf_worker.rs`, `apply_edit`) e o app
    refaz o trabalhador depois de queda reabrindo `state.base`
    (`pdf.rs`, ~l. 1671).
- **Módulos (`crates/papeo-pdf`):**
  - `document.rs`: `Document::open_with_password(bytes, &str)`; guarda a
    senha (tipo próprio, `Debug` redigido, zerado ao soltar) e a
    `Protection` lida do `/Encrypt` (algoritmo, revisão, `/P`, se a senha
    dada vale como de dono). `error.rs`: `Error::WrongPassword` (o `hayro`
    não distingue "sem senha" de "errada": o `papeo-pdf` sabe se alguém deu
    uma) e `Error::EncryptedUnsupported`.
  - `edit/mod.rs`, `edit/pages.rs`: no lugar da recusa, carregar com
    `load_mem_with_options(LoadOptions::with_password)`, conservar o
    `encryption_state` e, na incremental, deixar o `lopdf` re-cifrar os
    objetos novos. Na reescrita (páginas), regravar com
    `Document::encrypt(&estado lido)`: o spike (tarefa 1) provou que esse
    estado (chave do arquivo, `/O`, `/U`, `/OE`, `/UE`, `/Perms`, `/P`) mantém
    as duas senhas e as permissões nos quatro algoritmos, mesmo aberto só com
    a senha de abertura. As duas senhas só são necessárias para gerar
    proteção **nova** (inclusive "Atualizar para AES-256", que por isso exige
    o documento liberado como dono). R12 fica como rede de segurança
    (`lopdf` que não lê o arquivo, releitura que falha), sem limite por
    algoritmo.
  - Senha no `hayro` (spike): o `hayro` 0.9 recebe `&str` e usa os bytes
    UTF-8, e nas revisões 2 a 4 só autentica a senha de usuário. Por isso o
    papel e a validade da senha são decididos pelo `lopdf`
    (`authenticate_owner_password`/`authenticate_user_password`, com o
    Latin-1 das R2–R4 e o SASLprep das R5/R6), e o `hayro` recebe a senha
    saneada (R5/R6), a de usuário recuperada do `/O` (dono nas R2–R4) ou,
    quando essa não é UTF-8 (Latin-1 com acento), uma cópia decifrada pelo
    `lopdf` na memória só para desenhar; a base da gravação continua sendo o
    arquivo original. O PDF cifrado também é lido pelo `lopdf` ao abrir
    (permissões e papel da senha), no trabalhador.
  - Permissões por operação (R8): anotações → anotar; campo → preencher (ou
    anotar); texto adicionado, cobrir, carimbo/assinatura e troca de texto →
    modificar; páginas (girar, excluir, mover, duplicar, em branco, inserir)
    e "Extrair páginas" → montar (ou modificar); achatar → modificar.
    `EditError::Permission(bit)`; imprimir é recusado também no `pdf_print`;
    copiar é só na interface (a camada de texto continua servindo à busca).
  - `edit/protect.rs` (novo): a proteção da cópia (`Protect`: `keep`,
    `none`, `new { user, owner, permissions }`, `upgrade`), sempre `V5`/R6 na
    nova; `none`, `new` e `upgrade` num PDF protegido exigem o documento
    liberado como dono (`EditError::OwnerRequired`, R18). Chave do arquivo
    por `getrandom` (já no `Cargo.lock`, dependência do `lopdf`).
- **Trabalhador (`src-tauri/src/pdf_worker.rs`):** `Request::Open` passa a
  responder `encrypted` sem perder os bytes (ficam em `State.pending`, sem
  ler de novo do disco) e ganha `Request::Unlock { password }`, que abre o
  documento ou devolve `wrongPassword`. `State` guarda a senha para o
  `apply_edit` e o `AddSource { password }`. O cabeçalho JSON do quadro
  carrega a senha; `Request` ganha `Debug` manual que a esconde. Os pedidos
  são o contrato app↔trabalhador (arquitetura §12): os dois lados vêm do
  mesmo executável.
- **App (`src-tauri/src/pdf.rs`):** `start` não falha mais em `encrypted`:
  cria a janela com a `Entry` em `locked_doc` (sem páginas), e
  `pdf_unlock` conclui a abertura (`Meta` com `protection`). A senha fica
  em `Entry` (para refazer o trabalhador, R2 e R26) num `Zeroizing`
  (`zeroize` já está na árvore do `Cargo.lock`; vira dependência direta,
  sem crate novo na compilação). Gravação e `pdf_save_as(…, protect)`
  seguem como hoje (temporário e troca, releitura R13). `open_error`
  ganha `wrongPassword` e `encryptedUnsupported`; `pdfTooLarge` e
  `corrupt` continuam como estão.
- **Dados persistidos:** nenhum campo novo. `pdf-positions.json` (spec 36
  R9) continua guardando caminho, página e zoom, nunca senha;
  `Settings` e `signatures.bin` não mudam; nada entra no backup nem na
  sincronização. Arquivos antigos não são afetados.
- **Interface:** `src/lib/Pdf.svelte` (`meta.locked` pede a senha antes de
  mostrar; mensagens `perm*`, `ownerRequired`, `encryptedUnsupported` em
  `EDIT_ERRORS`; o `editEncrypted` saiu), `src/lib/PasswordAsk.svelte` com o
  estado em `src/lib/pdfPassword.svelte.ts` (um pedido por vez: abertura,
  "Desbloquear permissões…", fonte de "Inserir" e arquivos de "Juntar",
  este em `src/lib/pdfMerge.ts` para a janela principal e a camada da tela
  Documentos), `src/lib/pdf/ProtectDialog.svelte` (R15–R18, R21),
  `src/lib/pdf/protection.ts` (permissão por ferramenta e motivos) e os
  desativados do R8 em `EditBar.svelte`, `Sidebar.svelte`, `FormLayer`
  (inerte), na impressão e na camada de texto (`.nocopy`). Textos novos com `tk`/`t` em
  `src/lib/i18n/en/pdf.ts`. A senha vai da webview local ao backend por
  comando; strings de JavaScript não podem ser zeradas (limite aceito, a
  janela do leitor só carrega interface local). Limite conhecido, também
  aceito: as cópias da senha que o `lopdf` faz por dentro (`&str` nas
  funções de autenticação e no `EncryptionState`), as do JSON da IPC
  (Tauri e quadro app↔trabalhador) e as do `serde` não são zeradas; o que o
  Papeo guarda (`Password`, `Zeroizing`) é.
- **Comandos e permissões:** capability `pdf` ganha `pdf_unlock(password)`
  e `pdf_unlock_owner(password)`; `pdf_save_as`, `pdf_extract` e
  `pdf_insert_from` ganham `protect`/`password` opcionais; `pdf_meta` ganha
  `protection` (`algorithm`, `permissions`, `ownerUnlocked`; nunca a senha).
  `COMMANDS` em `src-tauri/build.rs`, `src/lib/api.ts`, `src/lib/devMock.ts`
  e `src/lib/pdf/mock.ts`. Nenhum comando novo para a `default` nem para os
  sites; `pdf_open` continua recebendo só o caminho (a senha vem depois, na
  janela). Atualizar `sdd/arquitetura.md` (§12 e o trecho dos comandos de
  PDF) no mesmo commit.
- **Concorrência:** a derivação da senha, a leitura e a gravação rodam no
  trabalhador; `pdf_unlock` é `async` e solta o lock do registro de PDF
  (lock próprio de `pdf.rs`) antes de `worker.call`; nada disso toma
  `AppState::lock()`. Um `pdf_unlock` por vez por janela (R3).
- **Segurança e privacidade:** senha só em memória (R22, R23); fixtures de
  teste usam senhas de teste conhecidas, nunca de uso real; mensagem de erro
  nunca repete a senha nem o caminho do arquivo; o hash da derivação
  (revisão 6) tem custo limitado pelo prazo do trabalhador. Sites remotos
  não alcançam nenhum desses comandos (capability `pdf` só nas janelas
  `pdf-*`). Permissões do PDF são uma cortesia ao autor, não uma barreira
  de segurança (quem tem o arquivo e a senha de abertura pode lê-lo): a
  mensagem do R8 não promete o contrário.
- **Plataformas:** igual nos dois sistemas; a conferência de abertura (R28)
  usa Acrobat, Chrome/Edge e Firefox nos dois e Preview no macOS.

## Tarefas

1. [x] Spike (fora do repositório; o `qpdf` não está na máquina, os PDFs
   foram gerados pelo `lopdf` e conferidos pelo `hayro`): gerar PDFs cifrados (RC4-40,
   RC4-128, AES-128, AES-256 R6; com senha só de dono e com senha de
   abertura) e provar com o `lopdf` 0.47: abrir com senha, atualização
   incremental re-cifrada, reescrita com `encrypt`, nova proteção AES-256;
   registrar quais combinações funcionam (decide R11, R12, R16) — evidência:
   `RESULTADOS.md` e decisão do Ygor.
2. [x] `papeo-pdf`: `open_with_password`, `Protection`, erros novos (R1–R3,
   R6, R7) — testes `opens_with_user_password_for_each_algorithm`,
   `wrong_password_is_reported`, `unsupported_filter_is_not_corrupt`,
   `latin1_and_utf8_passwords`; fixtures novas em `tests/fixtures/`.
3. [x] Trabalhador e `pdf.rs`: `Unlock`, janela bloqueada, senha em memória,
   refazer o trabalhador (R1–R4, R22–R26) — testes de unidade do quadro
   (`Debug` sem senha), autoteste: abre com senha, errada e certa, queda do
   trabalhador depois de desbloquear, bloqueio do app.
4. [x] Permissões do PDF no leitor e no editor (R5, R8, R9) — testes
   `permissions_map_to_tools`, `owner_password_unlocks_everything`; autoteste
   `pdf_meta.protection`.
5. [x] Editar e salvar mantendo a proteção (R10–R14, R21) — testes em
   `tests/edit.rs`: incremental num AES-128 e AES-256 com prefixo intacto e
   releitura com a senha; reescrita de páginas; recusa com motivo quando a
   proteção não pode ser mantida; fixture assinada e cifrada.
6. [x] "Salvar como" com proteção nova, extrair, achatar, inserir e juntar
   (R15–R20) — testes `tests/protect.rs`: AES-256 R6, permissões gravadas em
   `/P`, abre só com a senha; "sem proteção" exige dono; `qpdf --check` e
   `--requires-password` nos arquivos gerados (`tests/compat.rs`). O
   `qpdf` não está nesta máquina: os gerados são conferidos relendo com o
   `hayro` e o `lopdf` nos testes; `qpdf --check` fica para a conferência
   manual (tarefa 8).
   `qpdf --check` (qpdf 12.4.2 portátil, 2026-12-06), em 14 arquivos
   gerados pelo `papeo-pdf`: nova proteção, só dono, editada (incremental e
   reescrita), RC4/AES-128/AES-256 reescritos e atualizados, extraída,
   achatada e juntada. Achou dois defeitos, corrigidos: proteção nova de PDF
   sem `/ID` gravava `/Encrypt` sem `/ID` (agora entra um aleatório de 16
   bytes, `ensure_id`); `/Size` maior que o maior objeto + 1 depois de tirar
   os que sobram (`save_with` refaz o `max_id`). Teste
   `saved_files_have_a_valid_id_and_size`. Depois disso, os 14 sem aviso.
7. [x] Interface: `PasswordPrompt`, `ProtectDialog`, desativados, i18n pt/en,
   teclado e temas (R27) — `pnpm check`, `pnpm build`, `pnpm test` (testes
   `.mjs` de `src/lib/pdf/`) e matriz visual no mock do navegador.
8. [ ] Compatibilidade (R28) e arquitetura §12 atualizada (feito);
   conferência manual no macOS e no Windows, nos quatro leitores, pendente.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1–R4 | testes `opens_with_user_password_for_each_algorithm`, `wrong_password_is_reported`, `wrong_startxref_still_finds_the_encryption` (`papeo-pdf`), `locked_pdf_waits_for_the_password_and_keeps_it` (trabalhador), `unlocking_records_the_document_even_when_the_app_locked_meanwhile` (`pdf.rs`); autoteste novo (página recusada antes da senha, `wrongPassword`, senha certa) escrito e compilado com `--features selftest`, não executado; navegador (mock `?senha`, 1280×800 e 390×844, claro e escuro): campo com foco, "Senha incorreta." sem fechar, Enter confirma, documento só depois da senha | — | ok no app 0.24.0 (2026-12-06, conferência manual I2) |
| R5 | teste `owner_only_pdf_opens_without_asking`; `edits_the_owner_password_fixture_keeping_its_protection` | — | — |
| R6, R7 | testes `opens_with_user_password_for_each_algorithm`, `unsupported_filter_is_not_corrupt`, `latin1_and_utf8_passwords` | — | — |
| R8, R9 | testes `permissions_map_to_tools`, `owner_password_unlocks_everything`; autoteste (`permModify`, `notOwner`, dono libera a edição) não executado; navegador: ferramentas desativadas com o motivo no `title`, texto sem seleção, "Desbloquear permissões…" libera tudo | — | ok no app 0.24.0 (2026-12-06, conferência manual I3) |
| R10, R11, R13 | testes `incremental_keeps_the_prefix_and_reopens_with_the_password`, `page_rewrite_keeps_both_passwords_and_permissions`, `extract_and_flatten_keep_the_protection` | — | ok no app 0.24.0 (2026-12-06, conferência manual I4) |
| R12 | teste `refuses_to_save_when_the_protection_cannot_be_kept` | — | — |
| R14 | mesmo caminho do anexo comum (spec 37 R7) com a janela bloqueada; não testado com anexo cifrado | — | ok no app 0.24.0 (2026-12-06, conferência manual I7) |
| R15–R20 | testes `new_protection_is_aes256_revision_6_with_the_permissions`, `new_protection_needs_an_owner_password_to_restrict`, `removing_or_changing_the_protection_needs_the_owner`, `upgrade_keeps_both_passwords_with_aes256`, `insert_and_merge_take_encrypted_sources`, `merge_drops_the_protection_only_when_the_sources_allow_it`, `only_a_real_protection_change_counts_as_a_change` (M3: "Salvar como" sem proteção de PDF sem proteção mantém o histórico), `upgrade_keeps_a_pdfdoc_encoded_password`, `upgrade_with_the_same_owner_and_user_password_is_refused_with_the_reason`, `pdf_doc_encoding_differs_from_latin1_in_the_high_range`, `merge_job_of_an_old_generation_is_not_parked`; navegador: diálogo de proteção (manter, sem proteção com confirmação, nova com senhas repetidas, permissões, aviso de não recuperação e de senha curta; `?senha=mesma`: aviso de que não dá para atualizar para AES-256; `?juntado`: aviso de fonte protegida e "Proteger com senha…" já marcado, foco na senha, Esc cancela; 1280×800 claro e 390×844 escuro), senha da fonte de "Inserir" (errada e certa); `qpdf` ausente nesta máquina | — | ok no app 0.24.0 (2026-12-06, conferência manual I1); `qpdf --check` sem aviso em 14 arquivos gerados, depois da correção do `/ID` e do `/Size` (2026-12-06) |
| R21 | teste `signed_and_encrypted_keeps_the_signed_revision`; aviso no diálogo de proteção | — | — |
| R22, R23 | teste `debug_of_a_request_never_shows_the_password`; `Password` com `Debug` redigido e `Zeroizing`; nenhum campo persistido novo | — | busca nos logs do autoteste pendente |
| R24, R26 | evento `pdf-locked` a todas as webviews apaga o digitado (navegador: as quatro senhas do diálogo de proteção somem ao emitir `pdf-locked`); na janela principal e na tela Documentos o pedido de senha fecha (não conferido no navegador: o mock não simula o "Juntar" com senha); comandos recusam com `locked`; autoteste da queda depois de desbloquear (o trabalhador refeito usa a senha guardada) não executado | — | ok no app 0.24.0 (2026-12-06, conferência manual I5) |
| R25 | `Unlock` roda no trabalhador com o prazo e o teto dele; spike: abertura AES-256 R6 ~0,3–0,4 s em depuração | — | — |
| R27 | `pnpm check`, `pnpm test` (catálogo pt/en); navegador: Enter, Esc, setas nos rádios, foco no campo, 1280×800 e 390×844, claro e escuro | — | não verificado no app |
| R28 | conferência manual nos quatro leitores | — | ok no app 0.24.0 (2026-12-06, conferência manual I6) |
