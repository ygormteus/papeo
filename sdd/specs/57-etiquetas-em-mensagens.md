# 57 — Etiquetas em mensagens (leitor do WhatsApp)

- **Estado:** implementada (pedido do usuário, 2026-12-09; conferência no app nativo pendente)
- **Versão:** 0.29.0
- **Relacionadas:** 07 (tarefas e anotações), 52 (WhatsApp pelo leitor:
  R16 armazenamento, R28 trancadas, R35 favoritas, R39 mídia), 54
  (histórico do WhatsApp)

## Problema

Pedido do Ygor (2026-12-09): "recebo um áudio e o áudio fala sobre ISS, e
outro áudio está falando sobre folha de pagamento. Eu poderia botar uma
etiqueta no áudio […] a etiqueta já vem com a data que eu fiz ela".

Hoje a anotação do Papeo é uma por conversa e a tarefa se liga à conversa,
não à mensagem. O leitor do WhatsApp tem "Favoritar" (spec 52, R35), sem
assunto nem data, e a favorita some quando a conversa passa do limite de
mensagens guardadas (500, ou 10.000 com "guardar mais").

## Fora do escopo

- Etiquetas no leitor do Talk e no de e-mail, e nos sites abertos como
  página (o Papeo não enxerga as mensagens deles).
- Etiquetas no backup e na sincronização entre computadores: como tudo do
  leitor do WhatsApp (spec 52, R16), ficam só na pasta da conta.
- Sincronizar com as etiquetas do WhatsApp Business ou com as favoritas.
- Guardar cópia de foto, vídeo e documento etiquetados (só o texto e o
  áudio têm cópia).
- Transcrever o áudio etiquetado (etapa seguinte).
- Etiquetar várias mensagens de uma vez; cores de etiqueta.

## Requisitos

- **R1.** No menu de uma mensagem do leitor do WhatsApp, a pessoa deve
  poder etiquetá-la: um nome (até 40 caracteres, obrigatório) e uma
  anotação opcional (até 500). O Papeo guarda sozinho o dia e a hora em que
  a etiqueta foi posta. Os nomes já usados na conta aparecem como sugestão.
  A etiqueta fica neste computador: vale também sem conexão com o
  WhatsApp.
- **R2.** A mensagem etiquetada deve mostrar, na conversa, o nome da
  etiqueta e a data em que foi posta; o clique abre a etiqueta para mudar o
  nome ou a anotação (a data continua a da criação) ou para tirá-la.
- **R3.** O leitor deve ter uma lista "Etiquetas" com todas as mensagens
  etiquetadas da conta, das mais novas para as mais antigas, com nome,
  data da etiqueta, conversa, quem enviou, data da mensagem e um trecho
  (ou "Áudio" com a duração); a lista filtra por nome de etiqueta, pelo
  que a pessoa digitar (nome, anotação, texto, conversa) e, com uma
  conversa aberta que tenha etiquetas, por "só desta conversa".
- **R4.** Quando a pessoa clicar numa etiqueta da lista, o Papeo deve abrir
  a conversa na mensagem. Se a mensagem não estiver mais guardada na
  conversa (ou a conversa tiver saído da lista pelo limite de conversas),
  deve mostrar a cópia guardada com a etiqueta, sem carregar a conversa
  inteira à procura.
- **R5.** A etiqueta deve guardar a própria cópia do texto da mensagem (até
  4.000 caracteres) e, em mensagem de voz ou áudio de até 16 MB, a cópia do
  arquivo: continuam à mão (e o áudio toca) depois que a mensagem sai do
  histórico guardado. Se a cópia do áudio não puder ser feita (sem conexão
  e sem o arquivo já baixado, ou acima do espaço de R8), a etiqueta fica
  sem ela e a lista diz isso; a cópia é feita depois, quando a pessoa tocar
  o áudio na conversa ou salvar a etiqueta de novo.
- **R6.** Mensagem apagada para todos por quem a enviou perde a cópia do
  texto e do áudio; a etiqueta fica, com a marca de apagada. Mensagem
  editada por quem a enviou atualiza a cópia. Vale também quando a
  mensagem já saiu do histórico guardado.
- **R7.** "Apagar para mim" tira a etiqueta da mensagem; apagar a conversa
  tira as etiquetas dela (também quando isso vem de outro aparelho e a
  mensagem ou a conversa já não está guardada aqui); limpar a conversa as
  mantém (como as favoritas); desvincular a conta ou "Esqueci o PIN"
  apagam tudo junto com a pasta.
- **R8.** Limites: 500 etiquetas por conta e 300 MB de cópias de áudio por
  conta. No limite de etiquetas, o Papeo recusa a nova e diz por quê.
- **R9.** Etiquetas de conversa trancada só aparecem (na lista e na
  conversa) com "Trancadas" aberta; etiquetar, abrir e tocar a cópia
  respeitam o bloqueio do app e das trancadas, como as mensagens. Quando
  "Trancadas" fecha, as etiquetas dela saem da tela na hora, inclusive o
  diálogo de etiqueta que estiver aberto.
- **R10.** Se a mensagem for de visualização única, uma linha de chamada ou
  já apagada, então o Papeo não deve oferecer a etiqueta.
- **R11.** Se o arquivo das etiquetas tiver sido gravado por um Papeo mais
  novo, então o Papeo não deve mostrá-las nem gravar por cima: recusa a
  etiqueta nova dizendo para atualizar. Arquivo ilegível é posto de lado
  (`labels.json.bad`), e a conta segue com etiquetas novas; se nem pôr de
  lado der (arquivo preso por outro programa, depois de três tentativas
  de leitura), o Papeo também não grava por cima e pede para abrir de
  novo. Uma entrada malformada não derruba as outras, e o arquivo como
  estava fica guardado ao lado.

## Perguntas

- [x] Etiquetas no leitor do Talk: o Talk não guarda mensagens no
  computador nem tem menu por mensagem; seria outro armazenamento. Sim,
  numa etapa própria, em spec nova (Ygor, 2026-12-10).
- [x] Levar as etiquetas para o backup e para a sincronização? Elas têm o
  texto das mensagens e o endereço da conversa (número de telefone); hoje
  nada do leitor do WhatsApp sai do computador. Ficam fora por enquanto
  (Ygor, 2026-12-10).

## Design

- **Módulos:**
  - `crates/papeo-whatsapp/src/store/labels.rs` (novo, submódulo do
    `Store`): `Label` (chave, conversa, nome, anotação, data, cópia enxuta
    da mensagem, se tem áudio), `LabelView` (com o nome atual da conversa,
    se é grupo, se está trancada e se falta a cópia do áudio), `set_label`,
    `remove_label`, `labels`, `put_label_audio`, `label_audio`,
    `take_labels_changed`, e os ganchos chamados pelo `Store` em `update`
    (edição e apagada), `apply` (edição e apagada de mensagem que já saiu
    do histórico, com a mesma conferência de autoria), `delete_message`,
    `delete_chat`, `learn` (conversa que muda de endereço LID → número) e
    `set_locked` (a lista muda).
  - `src-tauri/src/whatsapp.rs`: `labels`, `label_set` (grava e, para
    áudio, copia o arquivo em segundo plano pelo mesmo caminho de
    `media`), `label_remove`, `label_audio`; `media_bytes` tirado de
    `media` sem mudar o que ela faz (`media` passa a aproveitar o áudio
    tocado para a cópia que faltava); `emit_labels` avisa a tela.
  - Interface: `src/lib/whatsapp/labels.ts` (puro: nomes sugeridos,
    filtro, marcas da conversa, o que pode ser etiquetado),
    `LabelDialog.svelte` (nome, sugestões, anotação, tirar),
    `LabelsPanel.svelte` (a lista num diálogo e a cópia guardada);
    `WhatsAppReader.svelte` ganha o item do menu (também sem conexão), a
    marca na mensagem e o botão "Etiquetas" ao lado da busca de conversas.
    A tela carrega a lista inteira e deriva dela as marcas.
- **Dados persistidos:** `labels.json` na pasta da conta do WhatsApp
  (`{v: 1, labels: [...]}`, gravação atômica junto com o resto do `Store`)
  e as cópias de áudio em `labels/<chave>` (chave: 16 bytes do SHA-256 de
  conversa, mensagem e hora). Diferente do resto da pasta, as etiquetas
  não voltam do WhatsApp: arquivo de versão mais nova não é lido nem
  regravado, e o ilegível é posto de lado (R11). Entradas inválidas do
  arquivo (chave fora do formato, sem nome, repetidas) são ignoradas. Ao
  abrir, a cópia de áudio que sumiu do disco deixa de constar e o arquivo
  de `labels/` sem etiqueta é apagado (menos quando houve entrada
  malformada: aí nada é varrido). A conversa nova que ficou sem mensagem
  sai da lista sem levar as etiquetas (`forget_chat`). Fora do backup, da
  sincronização e do diagnóstico.
- **Comandos e permissões:** `wa_labels(id)`, `wa_label_set(id, chat, msg,
  name, note)`, `wa_label_remove(id, chat, msg)`, `wa_label_audio(id, chat,
  msg)`, `wa_label_stored(id, chat, msg)` (a mensagem ainda está guardada
  na conversa?) em `COMMANDS`, capability `default`, `api.ts`, mock. Evento
  `papeo://wa-labels` (`{id}`, pelo `emit_ui`) quando a lista muda: a tela
  pede `wa_labels` de novo, e o filtro das trancadas vale em um lugar só.
- **Concorrência:** tudo sob o lock do `Store` da conta, nunca junto do
  `AppState::lock()`; a cópia do áudio baixa fora do lock e só grava se a
  etiqueta ainda existir e a conta não tiver mudado (mesmas guardas de
  `media`: época da conta e `lock::wipes`). A gravação da cópia (até
  16 MB) fica sob o lock do guarda de propósito: depois de desvincular, o
  guarda está vazio e nada é escrito na pasta apagada; a leitura para
  tocar fica fora dele. Gravar o `labels.json` na hora do comando segue o
  padrão do guarda (E/S curta sob o lock); se falhar, o laço da conta
  tenta de novo e, sem laço rodando, a próxima operação ou a saída.
- **Segurança e privacidade:** a cópia fica onde as mensagens já ficam (a
  pasta da conta), com as mesmas regras de bloqueio e de "Trancadas"; nada
  vai para o `organizer.json` (que entra no backup e na sincronização). A
  cópia respeita o "apagar para todos" (R6). O nome e a anotação são texto
  da pessoa, mostrados como texto.
- **Plataformas:** igual nas duas.

## Tarefas

1. [x] Armazenamento (R1, R5–R8, R10, R11) — testes em
   `papeo-whatsapp` (`store::labels::tests`).
2. [x] Comandos e ACL (R1, R4, R5, R9) — `tests/capabilities.test.mjs`
   confere só a consistência (`COMMANDS`, handler, capabilities; nenhum
   comando novo na capability dos sites), não o comportamento.
3. [x] Interface e mock (R1–R4, R9, R10) — `tests/wa-labels.test.mjs`;
   mock no navegador.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R2 | `label_keeps_its_date_name_and_copy` (nome numa linha e cortado em 40, anotação em 500, a data não muda ao editar, grava e relê igual, tirar); `tests/wa-labels.test.mjs` (nome limpo, sugestões sem repetir, marcas da conversa); mock no navegador (menu "Etiquetar…", sugestões, foco no nome, sem nome não salva, aviso, marca com nome e data, clique na marca muda e tira; claro e escuro) | não verificado no app | testes no Windows; não verificado no app |
| R3, R4 | `tests/wa-labels.test.mjs` (ordem, filtro por nome sem caixa nem acento, por conversa e pelo texto); mock no navegador (lista com conversa, autor, datas, trecho e anotação; filtros; o clique abre a conversa na mensagem; mensagem fora da conversa mostra a cópia com o aviso, na lista já aberta; Esc fecha; 1280×800 e 960×600, claro e escuro, inglês). Sem teste: `wa_label_stored` no backend; conversa fora da lista pelo limite de conversas; mensagem muito atrás numa conversa com "guardar mais" | não verificado no app | não verificado no app |
| R5 | `label_outlives_the_history_cap_with_text_and_audio` (texto e áudio continuam depois do corte do histórico, a cópia só entra em etiqueta de áudio, uma vez e até 16 MB, relida do disco, refeita quando some do disco, sai com a etiqueta); mock (o áudio toca da cópia; sem a cópia a lista diz). Sem teste: a cópia baixada do WhatsApp (`copy_label_audio`), o aproveitamento do áudio tocado e o teto de 300 MB | não verificado | não verificado |
| R6 | `revoke_and_edit_reach_the_copy_even_after_the_cap` (edição e apagada chegam à cópia dentro e fora do histórico; só o autor); mock (apagada para todos: a marca fica, a lista diz e não mostra o texto) | não verificado no app | não verificado no app |
| R7 | `deleting_and_moving_the_chat_follow_the_labels` (LID vira número, limpar mantém, "apagar para mim" tira, apagar a conversa tira todas); `a_newer_or_broken_file_is_not_written_over` (apagar a conversa ou a mensagem que já não está no guarda tira a etiqueta; a conversa nova sem mensagem sai sem levar as etiquetas); mock ("apagar para mim" tira da lista). Sem teste: desvincular e "Esqueci o PIN" (a pasta inteira sai, como antes) | não verificado no app | não verificado no app |
| R8, R10 | `limits_and_what_cannot_be_labelled` (visualização única e apagada recusadas; a 501ª recusada, mudar uma existente continua valendo); `tests/wa-labels.test.mjs` (`canLabel`); mock (visualização única sem o item no menu) | não verificado no app | não verificado no app |
| R9 | mock no navegador (a etiqueta de conversa trancada só entra na lista e na conversa com "Trancadas" aberta, e sai ao fechar). Sem teste: o filtro no backend (`whatsapp::labels`), o bloqueio do app e o diálogo de etiqueta fechando quando "Trancadas" fecha pelo prazo | não verificado | não verificado |
| R11 | `a_newer_or_broken_file_is_not_written_over` (versão mais nova intocada e etiqueta nova recusada; ilegível posto de lado; entradas inválidas ou malformadas ignoradas sem derrubar as outras, com os limites de nome e texto, e o arquivo como estava guardado ao lado; arquivo sem etiqueta sai da pasta das cópias quando não houve entrada malformada). Sem teste: arquivo preso que não pode ser lido ou posto de lado | — | testes no Windows |
