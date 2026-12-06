# 42 — Ler e-mail sem rede

- **Estado:** implementada (conferência no app nativo pendente)
- **Versão:** 0.23.0
- **Relacionadas:** 49 (espaço escolhido; substitui R3, R4 e R5), 09
  (e-mail), 27 (lista rápida), 28 (leitor completo),
  05 (bloqueio e privacidade), 11 (persistência), 16 (desfazer envio),
  37 (assinaturas cifradas, modelo de arquivo cifrado), 38 (leitor fiel)

## Problema

Sem rede (avião, trem, Wi-Fi caído, VPN fora), o leitor do Papeo mostra a
lista guardada pela spec 27, mas qualquer mensagem pede o servidor: abrir
dá "Sem conexão com o servidor". Quem já leu aquele e-mail, ou só precisa
consultar um código ou endereço recebido hoje de manhã, não consegue.

As specs 27 e 28 deixaram a leitura sem rede de fora porque guardar o corpo
no disco muda a privacidade do app (a lista guardada hoje só tem remetente,
assunto e 2 KB de prévia). Esta especificação propõe guardar o corpo, com
cifra, limite, limpeza e opção para desligar.

## Fora do escopo

- Escrever e enviar sem rede por conta própria: o envio continua pelo
  caminho da spec 16 e falha se não houver rede (o e-mail volta ao editor).
- Anexos acima de 10 MB (ficam só com nome e tamanho; R24).
- Imagens de fora (continuam bloqueadas; sem rede nunca carregam).
- Busca no texto guardado (a busca continua no servidor).
- Sincronizar a pasta inteira ou guardar tudo: só o que foi lido e uma
  pequena reserva das mais novas (R3). A spec 49 passou a adiantar a Caixa de
  Entrada até encher o espaço escolhido.
- Guardar e-mail de contas pelo site (webmail); só contas com leitor.
- Backup e sincronização dos e-mails guardados.

## Requisitos

### Guardar

- **R1.** Onde "Ler e-mail sem rede" estiver ligado, quando a pessoa abrir uma
  mensagem no leitor com sucesso, o Papeo deve guardar no disco a mensagem
  já limpa (cabeçalhos, HTML sem scripts, texto, lista de anexos com nome e
  tamanho, estado de lida e estrela) e os anexos dela (R24) sob conta,
  pasta, UIDVALIDITY e UID.
- **R2.** O Papeo deve guardar tudo cifrado: um arquivo por mensagem, com
  XChaCha20-Poly1305 e chave aleatória guardada no cofre de senhas, como as
  assinaturas do editor de PDF (spec 37, R18); nada de e-mail em texto aberto
  no disco.
- ~~**R3.** Onde a opção estiver ligada, o Papeo deve adiantar, com o leitor à
  vista e o app desbloqueado, as 20 mensagens mais novas da Caixa de
  Entrada que ainda não estiverem guardadas, uma por vez, sem marcá-las
  como lidas (`peek`) e parando se a pessoa agir ou a conexão cair.~~ Substituído pela spec 49, R8–R11.
- ~~**R4.** O Papeo deve guardar no máximo 200 mensagens e 200 MB por conta
  (anexos incluídos) e não guardar mensagem cujo conteúdo limpo passe de
  2 MB. Ao passar do
  limite, saem primeiro as lidas há mais tempo (última leitura mais
  antiga); a que acabou de ser aberta nunca sai por causa dela mesma.~~ Limites da conta substituídos pela spec 49, R4–R6 (2 MB por mensagem continua).
- ~~**R5.** O Papeo deve apagar da área guardada, a cada abertura do leitor com
  rede, as mensagens com mais de 60 dias desde a última leitura.~~ Substituído pela spec 49, R12.
- **R6.** Se a mensagem não couber nos limites, ou a gravação falhar, então o
  Papeo deve abrir a mensagem normalmente e seguir sem guardar, sem erro
  para a pessoa (registro no log local, sem o conteúdo).

### Ler sem rede

- **R7.** Se a conexão com o servidor falhar (sem rede, DNS, TLS, tempo
  esgotado) ao abrir uma mensagem que está guardada, então o Papeo deve
  mostrá-la do disco com o aviso "Sem conexão — mostrando a cópia guardada
  em {data}", sem marcá-la como lida no servidor.
- **R8.** Se a mensagem não estiver guardada, então o Papeo deve mostrar que
  ela precisa de conexão, com "Tentar de novo", sem apagar a lista da tela.
- **R9.** Quando a lista da pasta não puder ser atualizada por falta de rede,
  o Papeo deve manter a lista guardada (spec 27) com o aviso "Sem conexão",
  marcar com um ícone as mensagens que abrem sem rede e oferecer "Tentar de
  novo"; a pessoa não deve ver tela vazia.
- **R10.** O Papeo deve recusar abrir mensagem guardada de outra conta, de
  outra geração (UIDVALIDITY) da pasta ou de outra versão do formato; nesses
  casos, ela é tratada como não guardada (R8).
- **R11.** Quando a rede voltar e a pessoa reabrir a pasta ou pedir "Tentar de
  novo", o Papeo deve trocar o aviso pela lista do servidor; se a geração da
  pasta mudou (spec 09 R15), as mensagens guardadas daquela pasta devem sair
  do disco.
- **R12.** Quando uma lista nova do servidor (primeira leva, sem busca nem
  filtro) não trouxer uma mensagem guardada que estaria dentro da faixa de
  UIDs da leva, o Papeo deve apagar a cópia dela (foi excluída ou movida em
  outro aparelho).

### Ações sem rede

- **R13.** Sem rede, o Papeo deve deixar desabilitados, com a razão na dica,
  as ações que mudam o servidor: arquivar, spam, excluir, mover, marcar
  como lida/não lida, estrela, marcar todas como lidas, descadastrar pelo
  endereço de e-mail, salvar ou abrir anexo que não foi guardado e
  "Mostrar imagens". Anexo guardado (R24) abre e salva sem rede.
- **R14.** Sem rede, "Responder", "Responder a todos" e "Encaminhar" a partir
  de uma mensagem guardada devem abrir o editor com o texto citado; o envio
  continua exigindo rede e, se falhar, volta ao editor (spec 16).
  "Encaminhar" leva os anexos guardados da mensagem original, como com rede
  (R27); anexo não guardado aparece no editor como indisponível, com a
  razão, e não impede o envio dos demais (R28).
- **R15.** Quando a pessoa abrir uma mensagem guardada sem rede, o estado
  "lida" que ela vê é o do momento em que foi guardada ou lida pela última
  vez; a marcação no servidor nunca é feita em segredo para depois.

### Privacidade e limpeza

- **R16.** Enquanto o app estiver bloqueado, o Papeo não deve ler nem mostrar
  mensagens guardadas (os comandos recusam, como `mail_cached`).
- **R17.** "Esqueci o PIN" deve apagar a pasta inteira das mensagens guardadas
  e a chave de cifra (junto das outras limpezas de `lock.rs`); se a
  limpeza falhar, o app continua bloqueado como nas demais etapas (spec 05,
  R11).
- **R18.** Sair da conta, tirar o IMAP, mudar usuário, servidor ou porta, ou
  apagar os dados da conta devem apagar as mensagens guardadas dela
  (`mail::forget`); falha ao apagar é avisada.
- **R19.** Desligar "Ler e-mail sem rede" deve apagar todas as mensagens
  guardadas de todas as contas, depois de confirmar com a pessoa.
- **R20.** Em Preferências > E-mail, o Papeo deve mostrar quantas mensagens e
  quantos MB estão guardados por conta e oferecer "Apagar mensagens
  guardadas" por conta, com confirmação.
- **R21.** O Papeo não deve incluir as mensagens guardadas, a chave nem o
  índice no backup nem na sincronização; só a opção em si (booleano) vai
  com as preferências.
- **R22.** Se o arquivo de uma mensagem não abrir (chave ausente, cifra
  estragada, formato novo), então o Papeo deve tratá-la como não guardada e
  apagá-la; nunca regravar por cima de um índice ilegível sem antes tentar
  limpar a pasta.
- **R23.** Os textos novos devem existir em português e em inglês.

### Anexos (decisão do Ygor, 2026-12-02)

- **R24.** Onde a opção estiver ligada, o Papeo deve guardar, cifrados como
  a mensagem (R2), os anexos de até 10 MB cada da mensagem guardada: ao
  abrir com rede, depois de mostrar a mensagem, um por vez e sem atrasar a
  tela; no adiantamento (R3), só anexos de até 2 MB. O limite da conta
  (R4) conta mensagens e anexos juntos; ao passar dele, sai a mensagem
  inteira (com os anexos), pela mesma ordem de R4.
- **R25.** Quando a pessoa abrir, salvar ou encaminhar um anexo guardado, o
  Papeo deve usar a cópia guardada mesmo com rede (sem baixar de novo),
  conferindo tamanho e SHA-256 gravados; se a conferência falhar, então o
  Papeo deve apagar a cópia e, com rede, baixar do servidor; sem rede,
  avisar que o anexo não está disponível.
- **R26.** A lista de anexos da mensagem deve mostrar quais estão guardados
  para uso sem rede.

### Encaminhar com os anexos (decisão do Ygor, 2026-12-02)

Decidido ao aprovar esta especificação ("vamos já deixar com o envio dos
anexos"): a cópia sem rede guarda os anexos (R24–R26) e encaminhar leva os
anexos, com e sem rede.

- **R27.** Quando a pessoa encaminhar uma mensagem com rede, o Papeo deve
  abrir o editor já com os anexos da mensagem original (os da lista de
  anexos, na ordem dela), que a pessoa pode tirar antes de enviar; o envio,
  o rascunho no servidor (spec 18), as abas e a janela separada do editor
  (spec 38) e o envio agendado (spec 41) devem levá-los como qualquer
  anexo do editor. Se os anexos somados passarem do limite do editor
  (25 MB), então os que passarem devem aparecer como indisponíveis com o
  aviso "Os anexos passam de 25 MB.".
- **R28.** Enquanto não houver rede, quando a pessoa encaminhar uma mensagem
  guardada, o Papeo deve levar ao editor os anexos guardados, conferidos por
  tamanho e SHA-256 (R25); anexo não guardado (ou cuja cópia não conferiu)
  deve aparecer no editor como indisponível, com a razão, sem impedir o
  envio dos demais. O envio em si continua exigindo rede (spec 16).
- **R29.** Se o servidor falhar ao trazer os anexos não guardados por outro
  motivo que não a falta de rede (pasta mudada, por exemplo), então o
  Papeo deve abrir o editor mesmo assim, com os anexos guardados e os
  outros indisponíveis com o erro.
- **R30.** "Responder" e "Responder a todos" devem continuar sem os anexos
  da original, como nos clientes de e-mail comuns.

## Perguntas

Respondidas pelo Ygor em 2026-12-02: valem as recomendações, salvo
decisão anotada no item.

- [x] A opção vem ligada? **Recomendação:** desligada por padrão: guardar o
  corpo é um dado novo no disco; a primeira abertura do leitor mostra um
  convite curto "Ler e-mail sem rede" com o que será guardado.
- [x] Guardar só o que a pessoa abriu (R1) ou também reservar as 20 mais
  novas (R3)? **Recomendação:** os dois, mas o adiantamento (R3) só com a
  opção ligada, 20 mensagens, uma por vez, e sem tocar na marca de lida. O
  adiantamento custa banda e tempo de conexão; se pesar em contas grandes,
  ficar só com R1.
- [x] Guardar anexos? **Decisão do Ygor (2026-12-02):** sim, já nesta
  versão, inclusive para encaminhar sem rede (R24–R26): até 10 MB por
  anexo, 200 MB por conta com as mensagens.
- [x] Limites (200 mensagens, 50 MB por conta, 2 MB por mensagem, 60 dias).
  **Decisão:** 200 MB por conta com os anexos (R4, R24); o resto como
  recomendado.
  **Recomendação:** esses valores para começar; 50 MB equivale a algumas
  centenas de e-mails de texto. Ajustar com medição real.
- [x] Cifra e a chave no macOS: a chave vai a um arquivo 0600 ao lado
  (mesmo limite da spec 37). Aceitável? **Recomendação:** sim, com o mesmo
  aviso: a cifra protege a cópia isolada de um arquivo, não quem lê a pasta
  de dados inteira. O Windows usa o Gerenciador de Credenciais.
- [x] Cifrar também a lista guardada da spec 27 (`mail-cache`, hoje sem cifra)
  para ficar coerente? **Recomendação:** não nesta especificação; abrir
  outra para migrar com `version` 2 se a pessoa quiser a mesma proteção.
- [x] Sem rede, "Responder" abre o editor (R14) ou fica desabilitado?
  **Recomendação:** abre o editor: escrever a resposta no trem e enviar ao
  voltar a rede é o uso real; o envio já falha com segurança e volta ao
  editor (spec 16).
- [x] A opção é global ou por conta? **Recomendação:** global em
  `Settings.mail_offline` (padrão `false`), com o controle de apagar por
  conta (R20); por conta pode vir depois.
- [x] O que chama de "sem rede"? **Recomendação:** só erro de conexão
  (`ImapError::Io`, que `mail::describe` já traduz para "Sem conexão com o
  servidor"). Senha recusada e `papeo-stale:` não caem no guardado.

- [x] Encaminhar levando os anexos da original (com rede e, com os
  guardados, sem rede). **Decisão do Ygor (2026-12-02):** sim, nesta
  especificação (R14, R27–R30); a revisão de R14 feita na primeira
  implementação foi desfeita.
- [ ] **Nova (2026-12-02, implementação):** o convite "Ler e-mail sem rede"
  na primeira abertura do leitor (recomendação da primeira pergunta) não foi
  feito; a opção está em Preferências > E-mail e na busca das configurações.
  **Recomendação:** decidir junto do primeiro uso real.

## Design

- **Módulos:**
  - `crates/papeo-core/src/mail_offline.rs` (novo, puro): `StoredMessage`
    (`version`, `account` = `usuário@servidor:porta`, `folder`, `validity`,
    `uid`, `saved_at`, `read_at`, `sanitizer_version`, `view: MessageView`), `OfflineIndex`
    (mapa pasta → geração → UIDs, tamanho e `read_at`), regras de limite e
    de despejo (R4, R5, R12), tudo testável sem disco.
  - `crates/papeo-core/src/mailbox.rs`: `MessageView` (e `Attachment`)
    passam a `Deserialize` com `#[serde(default)]` nos campos, para o arquivo
    guardado ler versões antigas do próprio formato.
  - `src-tauri/src/mail_offline.rs` (novo): armazenamento por conta em
    `app_local_data_dir/mail-offline/<id>/`, um arquivo `<nome>.bin` por
    mensagem e `index.bin` cifrado, com lock próprio; cifra por
    `papeo_core::sync::seal/open` (dados associados
    `papeo/mail-offline/v1`) e chave de 32 bytes no cofre (`secrets`, id
    `mail-offline`), criada na primeira gravação (`src-tauri/src/vault_key.rs`,
    compartilhado com a fila da spec 41: `secrets::read_checked` separa "não
    existe" de "não deu para ler"; só o primeiro cria chave nova). Funções: `put`, `get`, `index`, `forget(id)`,
    `forget_all`, `clear(id)`, `usage(id)`, `prune`.
  - `src-tauri/src/mailbox.rs`: `open` grava depois de abrir com sucesso
    (fora do `with_reader`, no `blocking`, como `put_list` em `list`) e, em
    `ImapError::Io`, devolve a cópia guardada com `offline` e `saved_at`;
    `list` aplica R12 ao receber a primeira leva; `stale_check`, ao ver
    `Stale`, chama `drop_folder(id, folder)` como já faz com
    `mail_cache::drop_list`; adiantamento (R3) novo `prefetch(app, id)`.
  - `src-tauri/src/mail.rs`: `forget` (linha ~296, ao lado de
    `mail_cache::forget`) apaga também `mail_offline::forget`; mudança de
    usuário, servidor ou porta cai no mesmo caminho do `mail_cache::owner`.
  - `src-tauri/src/lock.rs`: `wipes` (próximo a
    `crate::mail_cache::forget_all`) chama `mail_offline::forget_all`, que
    apaga a pasta e a chave; entra no autoteste `recovery_case`.
  - `src-tauri/src/lib.rs`: `mail_offline::init(handle, app_local_data_dir/"mail-offline")`
    no `setup`, ao lado de `mail_cache::init`; o `selftest.rs` usa pasta
    temporária e chave só na memória (como `pdf_signatures::init_test`).
  - `src/lib/MailReader.svelte`: faixa de aviso, ícone "disponível sem
    rede" nas linhas, ações desabilitadas (R13), `Tentar de novo`;
    `Preferences` (E-mail): opção, uso e apagar (R19, R20).
  - Encaminhar (R27–R30): comando `mail_forward_attachments(id, folder,
    uid, indices, validity)` em `mailbox.rs`, montado pela regra pura
    `papeo_core::mailbox::forward_parts` (cada índice vem do guardado
    conferido, `stored_attachment`; os que faltam, de uma só busca no
    servidor por `full_raw`; até 64 anexos e 25 MB somados, na ordem).
    Devolve, por anexo, o conteúdo em base64 ou a razão (`missing`); sem
    rede, "Não foi guardado para usar sem rede.". A tela
    (`src/lib/mail/forward.ts`, `forwardStart`) põe os que vieram em
    `ComposeStart.attachments` (o mesmo caminho dos anexos escolhidos:
    envio, rascunho, abas, janela e agendado já os levam) e os outros em
    `ComposeStart.unavailable` (só à vista no editor; vão com o editor para
    a janela separada, nunca no envio nem no rascunho). O corpo encaminhado
    continua em texto: imagens embutidas sem nome (`cid:` só no HTML) não
    são anexos da lista e não vão; as com nome vão como anexo.
  - `src/lib/api.ts`, `src/lib/devMock.ts`: tipos e demonstração
    (`papeoMockOffline` para simular a queda; ver como já existe
    `papeoMockRecreate`).
- **Formato e custo:** guarda-se a `MessageView` já limpa (HTML
  sanitizado, imagens embutidas `cid:` já convertidas, sem imagens de fora),
  não o e-mail bruto: menor, sem reanálise na leitura. Cada anexo guardado
  vai num arquivo cifrado próprio (`<hash>-<n>.bin`), com tamanho e SHA-256
  no índice; anexo ainda não baixado entra pela fila depois da mensagem. Mensagem
  aberta aos pedaços (spec 28, mais de 512 KB) guarda só o corpo e a lista
  de anexos, que é o que a tela mostra. Gravar acontece depois de abrir, não
  atrasa a tela.
- **Dados persistidos:** `mail-offline/<id>/index.bin` e `<nome>.bin`
  (cifrados; `nome` = 16 bytes aleatórios em hex, escolhidos ao guardar a
  mensagem pela primeira vez e mantidos ao guardar de novo; só o índice
  cifrado liga o nome à mensagem. A primeira versão usava SHA-256 sem chave
  de pasta, geração e UID, que a lista em texto da spec 27 permitia
  conferir: entrada com esse nome sai do índice e do disco na primeira
  leitura, como cache). Só `app_local_data_dir`, modo 0600, gravação atômica
  (`write_private`/`write_atomic`). Fora do backup e da sincronização. Nova
  preferência `Settings.mail_offline` (`serde(default)` `false`, teste com
  arquivo antigo; `set_preferences` aceita `mailOffline`; vai no backup e na
  sincronização como booleano). Atualizar `sdd/arquitetura.md` §5.2, §6 (linha
  nova) e §10, e a spec 27 ("Fora do escopo": referência cruzada) no mesmo
  commit.
- **Comandos e permissões:** `mail_offline_index(id)` (UIDs guardados por
  pasta e geração, para os ícones), `mail_offline_usage()` (mensagens e
  bytes por conta) e `mail_offline_clear(id)` novos em `COMMANDS`
  (`src-tauri/build.rs`), capability `default` (nunca `services`); todos
  chamam `ensure_unlocked` como `mail_cached`. `mail_open` ganha, na resposta,
  os campos opcionais `offline: bool` e `savedAt`; `mail_prefetch(id)` novo
  (R3). `api.ts` e `devMock.ts` atualizados; o teste de capabilities
  (`capabilities.test.mjs`) cobre as quatro entradas.
- **Concorrência:** disco e cifra em `spawn_blocking`; Mutex próprio do
  armazenamento, nunca junto de uma conexão de leitura; com o Mutex em mãos
  pode-se pegar o `AppState::lock()` por um instante (`has_mail`, como em
  `mail_cache::update`), nunca o contrário, e nunca `add_child`, espera de
  webview nem bandeja. O adiantamento (R3) usa a conexão de leitura entre
  ações: cada mensagem é um pedido curto, e uma ação da pessoa o interrompe
  (sinalizador cooperativo). Gravar depois de `forget` ou de desligar a
  opção não desfaz: toda leitura ou gravação confere `has_mail` e
  `Settings.mail_offline` sob o Mutex (`Scope::with`), e `set_preferences`
  grava a opção desligada antes de `clear_all` pegar o Mutex. Cofre sem
  resposta: a operação não lê, não grava e não apaga nada (segue sem cópia).
- **Segurança e privacidade:**
  - Dado novo e mais sensível em disco: o corpo dos e-mails. Por isso: opção
    desligada por padrão, cifra (R2), chave no cofre, limites (R4), limpeza
    (R5, R18, R19), "Esqueci o PIN" (R17) e recusa enquanto bloqueado (R16).
  - O quadro de leitura é o mesmo (sem scripts, imagens de fora bloqueadas, CSP):
    o HTML guardado já foi limpo, e é limpo de novo se o limpador mudar
    (guarda `sanitizer_version`; versão diferente → tratada como não
    guardada, R22).
  - O arquivo cifrado depende da chave: a perda do cofre torna os e-mails
    ilegíveis e eles são apagados (R22). No macOS a chave fica em arquivo
    0600 da mesma pasta, então a cifra não protege de quem lê a pasta
    inteira (mesmo limite da spec 37).
  - Um site `svc-*` não alcança os comandos novos (ACL só `default`).
  - Nunca registrar assunto, remetente nem trecho de corpo no log.
- **Plataformas:** macOS e Windows iguais, fora a chave (arquivo 0600 ×
  Gerenciador de Credenciais).

- **Notas da implementação (2026-12-02):**
  - "Sem rede" é o erro `ImapError::Io` do leitor (inclui DNS, TLS e tempo
    esgotado), que agora chega à tela com a marca `papeo-offline:`
    (`papeo_core::mail::OFFLINE_MARK`; `api.isOfflineMail` e
    `errorMessage` tiram a marca). Token da Microsoft que não renova sem
    rede não cai no guardado (erro diferente).
  - Guardar acontece num thread depois de `mail_open` responder (mensagem
    e, em seguida, os anexos que faltam por uma conexão livre:
    `with_reader_slot(idle_only)`); ocupada, os anexos ficam para a próxima
    abertura. Mensagem de lista sem geração (`validity` nulo) não é
    guardada.
  - O adiantamento (R3) cede a qualquer comando do leitor que espera a
    conexão (contador de atividade em `with_reader_slot`) e só usa a
    conexão livre.
  - A tela não guarda a cópia mostrada sem rede no adiantamento da lista
    (`cache` do `MailReader`), e o clique numa já baixada sem rede não
    marca como lida (R15).
  - Opção desligada por outro caminho (sincronização): o próximo
    `mail_offline_index` apaga o que sobrou.
- **Revisão do PR #17 (2026-12-02):**
  - M1/M2: `enabled` é conferido dentro de `Scope::with`, sob o lock do
    armazenamento, em toda leitura e gravação; desligada, `get` (e
    `mailbox::offline_copy`) não devolve a cópia.
  - M3: nome de arquivo aleatório (Dados persistidos).
  - M4: `vault_key::get` só cria a chave quando o cofre diz que ela não
    existe; erro do cofre não apaga a pasta nem troca a chave.
  - Baixo (b): `begin_prefetch` recusa e `interrupted` para com o app
    bloqueado (R16).
  - Baixo (c): `mail_forward_attachments` recusa `validity` nulo (erro de
    geração, como as outras ações por UID) e, antes de baixar a mensagem
    inteira, pede o `RFC822.SIZE`: acima de 100 MB (`forward_fetch_fits`;
    na re-checagem, o teto deixou de ser o limite do editor, que barrava
    um anexo pequeno ao lado de um grande não pedido), os que faltam
    voltam "A mensagem é grande demais para baixar os anexos." sem baixar. A tela também corta pelo tamanho da
    lista (`forwardPick`) e descarta o resultado se a conta mudou durante
    a busca.
  - Baixo (f): `set_mail_account` e `mail_microsoft_login` chamam
    `mail_offline::forget_if_moved` quando usuário, servidor ou porta
    mudam (R18). A fila agendada não muda: a spec 41 R12 marca "Conta
    mudou".
  - Baixo (g): no adiantamento, os anexos só são guardados se a mensagem
    inteira tiver até 2 MB × 4/3 + 1 MB no servidor
    (`prefetch_fetch_fits`, pelo tamanho da lista); maior, ficam para
    quando a pessoa abrir. Baixar só as partes dos anexos exigiria ligar o
    índice do anexo à parte da `BODYSTRUCTURE`, que o leitor não faz.
  - Re-checagem L2: a gravação só vale se a conta de agora tem o mesmo dono
    (usuário, servidor e porta) da que a gravação capturou
    (`mail_cache::mail_owned_by`, sob o lock da área guardada).
    Autoteste (2026-12-06): gravar com a conta capturada com outro usuário
    devolve `Failed`; com a conta de agora, `Saved`.
  - Testes com servidor IMAP falso (`open_saves_and_offline_reads`,
    `not_stored_asks_for_connection`, `offline_does_not_mark_seen`,
    `prefetch_does_not_mark_seen_and_yields_to_actions`,
    `locked_app_refuses_offline_commands`, `forget_removes_offline_messages`,
    `stale_folder_drops_stored_messages`)
    não foram escritos: dependem de um `AppHandle` e de um servidor falso no
    app, que o projeto ainda não tem. `forward_offline_keeps_stored_attachments`
    existe (armazenamento real em pasta temporária com a regra do
    encaminhamento; R28). As regras foram cobertas no núcleo e no armazenamento (tabela
    abaixo) e o caminho da tela no navegador (`?demo`, `papeoMockOffline()`).
    `stores_attachments_under_ten_megabytes` e
    `corrupt_attachment_is_dropped_and_refetched` ficaram em
    `drops_over_two_megabytes` e `stored_message_is_not_plain_on_disk`.
  - 2026-12-04: o laço do adiantamento passou para o núcleo
    (`papeo_core::prefetch::prefetch_page`, com o app atrás de
    `PrefetchHost`) e é testado com o servidor IMAP falso com estado
    (`papeo_core::fake_imap`, só em teste), cobrindo o que
    `prefetch_does_not_mark_seen_and_yields_to_actions` previa. Os outros
    testes da lista acima seguem dependendo de um `AppHandle`.

## Tarefas

1. [x] Modelo e regras puras: limites, despejo, validade (R4, R5, R10, R12) —
   testes `evicts_oldest_read_first`, `drops_over_two_megabytes`,
   `other_generation_is_not_valid`, `deleted_in_range_is_dropped`.
2. [x] `MessageView` com `Deserialize` e ida e volta (R1, R22) — teste
   `message_view_round_trips_and_reads_old_file`.
3. [x] Armazenamento cifrado com chave no cofre (R2, R22) — testes
   `stored_message_is_not_plain_on_disk`, `missing_key_drops_the_file`,
   `wrong_account_is_ignored`.
4. [x] `Settings.mail_offline` (R19, R21) — teste `mail_offline_defaults_to_false`
   e `backup_has_no_stored_messages`.
5. [x] Gravar ao abrir e ler no `ImapError::Io` (R1, R6, R7, R8, R15) —
   testes com servidor IMAP falso: `open_saves_and_offline_reads`,
   `not_stored_asks_for_connection`, `offline_does_not_mark_seen`.
6. [x] Limpeza: `mail::forget`, `forget_all` e `lock::wipes` (R17, R18) —
   testes `forget_removes_offline_messages`, autoteste `recovery_case`
   ampliado.
7. [x] Geração mudou e lista nova (R11, R12) — teste
   `stale_folder_drops_stored_messages`.
8. [x] Comandos `mail_offline_index`, `mail_offline_usage`,
   `mail_offline_clear`, `mail_prefetch` e ACL (R3, R16, R20) —
   `capabilities.test.mjs`, teste `locked_app_refuses_offline_commands`.
9. [x] Adiantamento (R3) — teste `prefetch_does_not_mark_seen_and_yields_to_actions`.
10. [x] Leitor: avisos, ícones, ações desabilitadas e editor offline (R8, R9,
    R13, R14) — conferência no navegador (`?demo` com queda simulada,
    1280×800 e 390×844, claro e escuro) e no app, desligando a rede.
11. [x] Anexos guardados: gravar, conferir, abrir, salvar e encaminhar sem
    rede (R24–R26) — testes `stores_attachments_under_ten_megabytes`,
    `corrupt_attachment_is_dropped_and_refetched`,
    `forward_offline_keeps_stored_attachments`.
12. [x] Preferências: opção, uso, apagar (R19, R20) e textos pt/en (R23).
13. [x] Atualizar `sdd/arquitetura.md` (§5.2, §6, §7.1, §10, §12) e esta tabela.
14. [x] Encaminhar com os anexos, com e sem rede (R14, R27–R30) — testes
    `forward_takes_attachments_from_server`,
    `forward_offline_keeps_stored_and_marks_missing`,
    `forward_respects_the_editor_limit` (núcleo),
    `forward_offline_keeps_stored_attachments` (app),
    `tests/mail-forward.test.mjs`; navegador `?demo` com e sem rede.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `put` depois de `mail_open` (`mailbox::open`, thread); `message_view_round_trips_and_reads_old_file`; navegador `?demo`: abrir com a opção ligada guardou (ícone e uso em Preferências) | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R2 | `stored_message_is_not_plain_on_disk` (nem código, nem pasta, nem conta no arquivo; nome aleatório), `file_names_are_random_and_old_names_go`; chave no cofre `mail-offline` (`vault_key`), `vault_error_never_creates_a_key`, `vault_error_keeps_what_is_stored` | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R3 | `mail_prefetch` → `prefetch_run` (20 mais novas, `open_message` sem marcar lida, conexão livre, para com atividade ou com o app bloqueado); navegador: 20 guardadas ao abrir a Caixa de Entrada; servidor IMAP falso (`prefetch::tests`): `saves_newest_first_without_marking_seen_and_skips_stored` (só `BODY.PEEK[]`, nada marcado no servidor), `busy_connection_does_nothing` | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R4 | `evicts_oldest_read_first`, `put_keeps_stored_attachments`, `drops_over_two_megabytes` | testes do núcleo (iguais nas duas) | testes no Windows |
| R5 | `old_reads_expire`; `prune` no `mail_folders` com sucesso | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R6 | `put` devolve `false` sem erro para a pessoa (log sem conteúdo); `drops_over_two_megabytes` | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R7 | `mail_open` com erro `papeo-offline:` devolve `get` (`offline`, `savedAt`); com a opção desligada, nada (`disabled_option_hides_the_copy`); navegador: aviso "No connection — showing the copy saved on …" com "Try again" | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R8 | navegador: não guardada sem rede mostra "This message needs a connection to open." com "Try again" e a lista fica | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R9 | navegador: lista mantida com o aviso, ícone "Opens offline" (`mail_offline_index`) e "Try again", 1280×800 escuro e 390×844 claro | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R10 | `other_generation_is_not_valid`, `wrong_account_is_ignored` | testes do núcleo (iguais nas duas) | testes no Windows |
| R11 | `stale_check` chama `drop_folder`; `drop_missing` tira outra geração (`deleted_in_range_is_dropped`) | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R12 | `deleted_in_range_is_dropped`; `list` chama `drop_missing` na primeira leva sem busca nem filtro | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R13 | navegador: arquivar, spam, excluir, mover, não lida, estrela, marcar todas, estrela da lista e barra das escolhidas desabilitados com "— No connection to the server."; descadastrar por `mailto:`, "Mostrar imagens" e anexo não guardado também; atalhos `e`, `#`, `s`, `u` ignorados | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R14 | Responder/encaminhar abrem o editor com a citação (o editor não depende de rede); anexos do encaminhar em R27–R28 | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R15 | `MailReader`: cópia sem rede não entra no `cache` nem marca lida; clique em já baixada sem rede não chama `mail_set_flag` | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R16 | `mail_offline_index`, `mail_offline_usage`, `mail_offline_clear`, `mail_prefetch` chamam `ensure_unlocked`; o adiantamento em curso para ao bloquear (`interrupted`); `interruption_stops_before_the_next_message` (servidor IMAP falso: para antes dos anexos e da próxima) | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R17 | `lock::wipes` chama `mail_offline::forget_all` (pasta e chave); autoteste `recovery_case` ampliado com `mail-offline/` (só macOS/Linux; não rodado aqui) | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R18 | `mail::forget` chama `mail_offline::forget` e devolve a falha; `forget_if_moved` em `set_mail_account` e `mail_microsoft_login` (servidor, porta ou usuário trocados) | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R19 | `set_preferences` com `mailOffline: false` chama `clear_all`; gravação a caminho não sobrevive (`disabling_stops_a_write_in_flight`); Preferências pede confirmação (a chave fica ligada até confirmar); navegador | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R20 | Preferências: "Gmail 20 messages, 1.6 MB" e "Delete saved messages" com segundo clique; navegador | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R21 | `backup_has_no_stored_messages`, `mail_offline_defaults_to_false`; pasta própria fora do backup e da sincronização | testes do núcleo (iguais nas duas) | testes no Windows |
| R22 | `missing_key_drops_the_file`, `wrong_account_is_ignored`, `empty_index_removes_the_folder`; `get` apaga a que não abre | testes do núcleo (iguais nas duas) | testes no Windows |
| R23 | `node tests/i18n.test.mjs` (pt e en, interface e Rust) | testes do núcleo (iguais nas duas) | testes no Windows |
| R24 | `store_attachments` (10 MB ao abrir, 2 MB no adiantamento; `fits_attachment` e `prefetch_fetch_fits` em `drops_over_two_megabytes`); conta no limite (`evicts_oldest_read_first`) | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R25 | `stored_message_is_not_plain_on_disk` (SHA-256 errado não abre); `attachment` apaga a cópia e o comando baixa do servidor; salvar e abrir usam a guardada antes do servidor | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R26 | navegador: anexo com o ícone "Saved to read offline"; `mark_stored` na resposta | não verificado | testes no Windows (núcleo, `cargo test -p papeo --lib`, Node) e navegador; app nativo não verificado |
| R27 | `forward_takes_attachments_from_server`, `forward_respects_the_editor_limit`, `forward_fetch_is_cut_by_message_size`; `tests/mail-forward.test.mjs` (`forwardPick`); anexos em `ComposeStart.attachments` (mesmo caminho de envio, rascunho, abas, janela e agendado); navegador `?demo`: "Seu extrato chegou" encaminhada com `proposta.pdf` e `apresentacao.mp4`, removíveis, 1280×800 | não verificado | testes no Windows e navegador; app nativo não verificado |
| R28 | `forward_offline_keeps_stored_and_marks_missing`, `forward_offline_keeps_stored_attachments` (guardado vai; SHA-256 errado e não guardado ficam com a razão); navegador com `papeoMockOffline()`: `proposta.pdf` vai e `apresentacao.mp4` aparece "Unavailable: …", tirado pelo teclado (Enter), 1280×800 escuro e 390×844 claro | não verificado | testes no Windows e navegador; app nativo não verificado |
| R29 | `forward_parts` marca só os que faltavam com o erro do servidor; `MailReader.forward` abre o editor mesmo com erro no comando (todos indisponíveis com a razão) | não verificado | testes no Windows; app nativo não verificado |
| R30 | `replyStart` não leva anexos (sem mudança) | não verificado | revisão do código |
