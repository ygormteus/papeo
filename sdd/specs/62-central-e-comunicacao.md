# 62 — Central de comunicação, redes sociais e desempenho

- **Estado** em andamento, com implementação e revisão concluídas. Falta o aceite nativo.
- **Versão** 0.31.1 em preparação. A publicação depende da validação nos aplicativos instalados.
- **Relacionadas** [lista rápida](27-lista-do-email-rapida.md), [Talk](29-leitor-do-talk.md), [carregamento](39-carregamento-sob-demanda.md), [conversas](40-nao-lidas-por-pasta-e-conversas.md), [agendamentos](41-envio-agendado.md), [leitura offline](42-email-sem-rede.md), [busca global](47-busca-global.md), [WhatsApp](52-whatsapp-pelo-leitor.md) e [confirmação de entrega](61-confirmacao-de-entrega.md).

## Problema

É fácil perder uma resposta entre várias contas de e-mail, conversas e sites. Uma mensagem com o mesmo assunto pode ser de outra pessoa. O histórico cresce e ocupa a interface mesmo quando apenas algumas mensagens estão visíveis. Uma falha de gravação pode deixar o histórico diferente do que a tela mostrou.

## Fora do escopo

- Ler DMs de sites por extração, automatizar contas pessoais, armazenar tokens da página ou iniciar serviços externos. As APIs empresariais da Meta e um cliente nativo do Telegram exigem decisões próprias.
- Enviar uma mensagem, apagar e-mail, confirmar presença, marcar toda uma conversa como resolvida ou reenviar um envio incerto por inferência.
- Compartilhar uma caixa entre usuários ou computadores. As contas continuam com suas sessões e permissões próprias. As tarefas explicitamente salvas seguem a política do Organizador.
- Instalar o Ollama ou baixar modelos. Não há provedor externo para substituir uma instalação indisponível.

## Requisitos

- **R1.** Na ausência de vínculos explícitos, o agrupamento por assunto deve exigir participantes identificáveis iguais em De, Para e Cc, descartar listas antigas sem Cc e resumos com mais de um remetente, destinatários incompletos, grupos de endereços vazios ou campos de endereço repetidos, desconsiderar endereços próprios, conservar a janela de 30 dias e excluir encaminhamentos. Desagrupar limpa seleção e expansão. Quando uma gravação do WhatsApp falhar, a conversa deve continuar recuperável e a aplicação deve sinalizar o erro e tentar de novo com intervalo limitado.
- **R2.** A abertura deve adiar telas opcionais. A paleta deve preparar a pesquisa por conta, cancelar consultas superadas entre comandos IMAP, limitar a ordenação à janela solicitada e ceder a conexão ao leitor. Históricos longos devem preservar a posição e permitir leitura integral. O Talk pode reaproveitar salas recentes da mesma geração. A mídia do WhatsApp deve trafegar em bytes e o adiantamento do e-mail deve agrupar gravações do índice.
- **R3.** Em Adicionar serviço, a pessoa deve poder escolher Instagram Direct, Messenger, LinkedIn, Meta Business Suite, Google Chat, Bluesky e Element / Matrix. A interface deve mostrar as capacidades do serviço. No Discord, deve ser possível iniciar nas DMs e guardar links de canais ou conversas da conta. Abrir o navegador exige ação explícita.
- **R4.** A caixa unificada deve reunir os leitores de e-mail escolhidos que estejam no modo atual. Deve abrir cópias locais, paginar, mostrar falhas por conta e permitir atualização independente. Uma mensagem deve conservar conta, sessão, servidor, endereço, pasta, UIDVALIDITY e UID. O histórico entre pastas só usa vínculos explícitos da conta e elimina cópias.
- **R5.** Os filtros combináveis, buscas salvas, etiquetas por regra com prévia, pastas favoritas e seleção de anexos devem operar sobre os resumos disponíveis. O leitor deve exibir convites compatíveis em horário local quando a zona for interpretável. Modelos editáveis pertencem à conta. O editor deve alertar sobre menção a anexo ausente antes de enviar ou agendar.
- **R6.** Um rascunho novo deve ficar preso à identidade de origem. A interface deve mostrar o remetente e bloquear a troca da conta com edição em curso. No SMTP manual, o Papeo deve solicitar credencial própria, conferir TLS e login sem enviar e validar o destino na fila. A aba Envios distingue espera, falha, devolução, agendamento, atraso, troca de conta e envio incerto. Este último precisa de conferência humana.
- **R7.** Um e-mail, chat ou site pode originar uma pendência com pessoa, etiquetas e prazo. Há quatro estados. O vencimento de uma espera ou adiamento a recoloca em A responder. Sinalizar uma possível resposta exige uma mensagem de Enviados identificável e uma resposta posterior vinculada de um destinatário externo, sem automação reconhecida. A conclusão é manual e não altera o original. Nem toda pasta está carregada.
- **R8.** A central deve associar contatos manualmente, buscar nos leitores, permitir consultar uma sala do Talk sob demanda e restaurar uma divisão de duas ou três contas com ordem e orientação. Uma identidade diferente ou conta destacada, removida ou fora do modo impede a restauração. A busca do WhatsApp exclui conversas sem acesso.
- **R9.** No Talk, a busca deve navegar pelas mensagens carregadas. Editar ou apagar uma mensagem própria de texto exige que o servidor autorize a ação e que o contexto da mensagem continue válido. A exclusão precisa de confirmação.
- **R10.** Quando a pessoa autorizar, o assistente deve processar um trecho revisável no Ollama local e oferecer resumo, sugestão de resposta, tradução ou identificação de tarefas. O resultado aparece como texto. Usá-lo num rascunho ou tarefa exige outra ação. O bloqueio interrompe o processamento no Papeo.
- **R11.** Todo acesso à central deve exigir identidade atual, modo permitido, janela autorizada e app desbloqueado. Uma gravação concorrente com revisão antiga deve falhar. As listas rápidas de e-mail e os registros da central devem usar armazenamento cifrado separado do backup e da sincronização.
- **R12.** A interface deve ser navegável por teclado e preservar os temas claro, escuro e OLED. Os leitores devem responder à largura real do painel. Coleções extensas devem permitir alternar entre descarte de linhas distantes e leitura contínua.

## Perguntas para o aceite

- [ ] Os provedores aceitam login, autenticação adicional, abertura de canais, mídia e notificações no WebView2 e no WKWebView das versões suportadas?
- [ ] Quais são os tempos de abertura e busca, memória total e uso de CPU no mesmo equipamento com uma, cinco e dez contas? A redução de JavaScript ou de nós na tela, sozinha, não responde a essa pergunta.
- [ ] A migração em cópia de uma sessão de teste, a reabertura após falta de espaço e o procedimento de recuperação foram confirmados em ambos os sistemas?

## Design

### Módulos e dados

- `src/lib/communication/` é carregado sob demanda. A central começa com duas rotinas de leitura local. A atualização IMAP manual combina até duas contas por vez. Cada lista leva a geração do servidor. A regra só classifica. O painel de anexos indica mensagens candidatas. As ações de correio continuam no leitor de origem.
- `papeo-core::communication` define `Scope`, `Origin`, `Record` e `Board`. O escopo é o serviço, sessão, URL, tupla de e-mail ou Talk e estado de leitor WhatsApp. Nos sites, o Papeo identifica a sessão local, sem poder confirmar se a pessoa trocou de usuário dentro da mesma página. Os vínculos de contato são explícitos.
- `src-tauri/src/communication.rs` grava em `app_local_data_dir/communication/<id>/` com arquivo por identidade, chave própria e revisão por registro. Limites de 2.000 itens e 4 MiB antes da cifra. O evento `papeo://central-changed` leva só o id. Os painéis de uma divisão são validados juntos. Se faltar o acesso a algum deles, a lista permite excluir a divisão sem revelar as identidades nela salvas. A abertura prepara sites fora da tela e só troca a seleção se todos estiverem disponíveis e a divisão e o modo anteriores continuarem os mesmos. Os contadores usam apenas prazos. Apagar dados da conta e esquecer o PIN incluem a limpeza da central. O formato não entra em `services.json`.
- `mail_cache.rs` abre a lista rápida anterior só se versão e proprietário coincidirem. Cifra ao migrar, com chave própria e arquivo privado. A cópia de mensagem completa permanece independente. `mail_offline.rs` reaproveita o índice em lotes de até quatro itens. Identificadores da lista são atualizados com intervalo e ao fim do adiantamento.
- `relay.rs` associa uma credencial SMTP à conta com senha. A credencial não volta à interface. A fila confere o perfil efetivo antes do envio. Uma falha ao abrir o cofre ou gravar o estado de recuperação preserva o item. Agendamentos de outro remetente não entram na cota e voltam a ficar acessíveis se a identidade original for restaurada na mesma sessão. O fluxo OAuth da Microsoft continua separado. Um rascunho antigo na fila conserva a conferência do endereço e servidor anteriores.
- `store/blocks.rs` lê a lista antiga do WhatsApp. Até 128 mensagens, grava uma lista. Acima disso, publica um manifesto atômico depois de gravar os blocos verificados por conteúdo em `msgs/<hash>.parts/`. A troca do índice e a união de conversas preservam a origem até a gravação do destino. Uma união de conversas trancadas protege o destino no índice antes de gravar mensagens com o novo identificador. O leitor recusa histórico sem índice legível e protege arquivos e blocos órfãos, inclusive quando o manifesto e a entrada da conversa no índice estão ausentes. A gravação aguarda a recuperação da origem. Ao limpar antes da primeira chegada, a recuperação conserva favoritas, reconhece repetições pelo identificador e mantém as chegadas novas. Para associar contatos em lotes a partir de 128 pares, o leitor enumera os arquivos uma vez, inclui blocos órfãos e volta à consulta individual se o diretório não puder ser lido com segurança. Desvincular invalida buscas, revoga a marca local de vínculo e impede nova vinculação até concluir a limpeza, inclusive após reinício. O índice protege o número mesmo quando só restou a associação com o identificador antigo. A união aguarda o primeiro uso do histórico. Repetições de mensagens removidas ficam bloqueadas durante uma falha de gravação. O campo opcional `mergedLids` distingue uma união já confirmada de um histórico ainda por recuperar. O número que recebeu o conteúdo e o número atual do contato ficam registrados separadamente. Durante a troca, o índice indica se o diário temporário `joins.json` está ativo. Ele registra o estado da conversa, as associações e os identificadores de conteúdo da lista ou do manifesto antes e depois da troca. Uma queda antes da publicação conserva o estado anterior. Depois da publicação, o leitor reconhece o destino já gravado e confirma a recuperação antes de trocar esse arquivo de novo. Um diário ativo ausente, vazio ou ilegível impede a abertura. Um diário que sobrou depois da confirmação é ignorado e removido. Uma exclusão explícita durante a união registra no índice quais arquivos serão removidos, preserva as outras conversas e impede que uma nova chegada releia o histórico excluído. A remoção pode ser retomada sem apagar a chegada seguinte. Quando o índice está vazio, o leitor grava os identificadores, as trancas, o horário da última mensagem e o prazo de expiração do primeiro lote antes do conteúdo, sem nomes ou prévias. Uma repetição ou chegada antiga não pode alterar esse prazo. Se houver uma queda antes da confirmação final, a mensagem gravada já pode ser localizada por sua conversa. Antes de criar os primeiros blocos em um destino inteiramente novo, o leitor grava uma lista vazia legível. Blocos antigos sem manifesto continuam protegidos. Uma nova associação só redireciona a origem se ela ainda não tiver sido incorporada. Uma origem remanescente só é removida após conferir o destino, inclusive depois de liberar a conversa da memória. Enquanto a limpeza depende do destino, a falta do arquivo na primeira leitura protege a cópia antiga e mantém as mensagens novas na fila de gravação até recuperar o arquivo anterior. Na reabertura, uma entrada perdida ou um arquivo de destino ilegível impede a limpeza da última cópia. Uma versão antiga pode não reconhecer o novo histórico. Antes de testar retorno de versão, preserve uma cópia integral da pasta de dados com o aplicativo fechado.
- `store/link.rs` registra a abertura da sessão antes de ler o histórico. Só encerra a marca após uma parada limpa. Um byte reservado e duas marcas independentes permitem revogar o vínculo mesmo quando há restrições na pasta da sessão. Um índice incerto admite apenas o uso do site ou a remoção confirmada. Uma falha total de gravação e remoção mantém o leitor indisponível, informa que o vínculo pode continuar ativo e permite repetir o pedido. Nenhuma tentativa pode garantir a persistência se todos os meios forem recusados. Uma revogação gravada com limpeza incompleta oferece **Desvincular** novamente após reinício. Uma sessão interrompida sem revogação exige **Verificar vínculo**. Nesse fluxo o leitor inicia vazio, usa apenas a sessão existente e só abre o histórico após a conexão confirmada. Uma falha de persistência impede ativar o leitor. A verificação não aceita novo pareamento.
- `HistoryRow.svelte` usa um observador por lista a partir de 151 itens. Preserva altura, foco, seleção, mídia em reprodução e alvos de navegação. O botão de leitura contínua mantém todas as linhas. As caixas de correio, conversas e modelos no estado da aplicação continuam ocupando memória.

### Comandos, acesso e concorrência

Os comandos novos são declarados em `src-tauri/build.rs`, `generate_handler!`, permissões geradas, capability `default`, `src/lib/api.ts` e `devMock.ts`. A capability `services` continua limitada a `service_notify` e `service_status`. Nenhum dos comandos abaixo fica disponível ao site.

| Comando | Regra |
|---|---|
| `central_list`, `central_change` | Janela principal ou leitor correspondente. Uma janela de composição só acessa modelos da sua própria conta. A revisão evita sobrescrever uma edição simultânea. |
| `central_deadlines`, `central_review`, `central_wa_search`, `central_open_chat`, `central_workspace` | Prazos, situação de envios, busca, retorno à origem e abertura da divisão. Cada operação valida a origem e as janelas autorizadas. |
| `social_open` | Janela principal, sessão ativa e destino aprovado pelo catálogo ou por validação de canal Discord. Não aceita consulta nem segredo no link. |
| `mail_search_session`, `mail_search_global` | Rodada por janela principal, com cancelamento por geração. Slot ocupado sinaliza resultado parcial. A consulta já enviada termina antes de devolver o fluxo IMAP. |
| `mail_folders`, `mail_cached`, `mail_list`, `mail_open`, `mail_open_draft` e ações de leitura, marcação, movimentação e exclusão | Exigem a identidade atual do serviço. Uma falha ao ler ou decifrar a lista rápida fica visível por conta. A janela da mensagem oculta o assunto durante uma pausa. Uma leitura inicial interrompida aguarda a volta do acesso e não disputa o pacote com outra tentativa. A troca de login invalida a janela, remove o título e descarta o acesso a corpo e impressão. |
| `mail_view_start` | Entrega única na janela de origem. Durante uma pausa, só retorna o id local em `waitingFor`. A janela confere o estado uma vez e retoma mesmo se tiver recebido apenas o estado de volta. O pedido de impressão expira quando a própria conta perde acesso. |
| `mail_view_print` | A janela registra o pedido manual ou automático antes de preparar a página. Após carregar as imagens, só a mesma sequência pode consumir a autorização. Troca de login ou pausa da conta invalida o pedido inclusive quando as revisões são agrupadas. |
| `mail_view_window`, anexos, recibos, transcrição e ações interativas do editor | Validam identidade, modo e PIN. A aba e a janela preservam o editor oculto durante a pausa. Ações que esperam um anexo, salvamento, cofre ou acesso à fila perdem a autorização mesmo se a pessoa já voltou ao modo original. O backend valida a autorização temporária na aceitação do envio e no agendamento. Envios anteriormente aceitos pela fila mantêm a validação do remetente. |
| `mail_scheduled`, `mail_schedule_now`, `mail_schedule_edit`, `mail_schedule_cancel` | Validam o remetente, o modo, o leitor e o PIN. Ao antecipar o envio, preservam uma cópia cifrada em trânsito até a decisão da fila. A fila de destino precisa gravar o arquivo cifrado antes de liberar a origem. Uma interrupção nessa passagem exige conferir o envio. |
| `wa_link` | A opção `verify` confirma uma sessão interrompida. Sem confirmação, busca, conversas e notificações continuam indisponíveis. |
| `mail_relay` | Configura, consulta, testa ou restaura o destino automático. Testar não faz submissão SMTP. |
| `talk_rooms`, `talk_messages`, `talk_change` | Conta e geração corretas. Para alterar conteúdo, valida o servidor, a autoria e a versão antes da ação. |
| `local_assist` | Um pedido ativo por aplicativo, com consentimento, cancelamento e verificação da origem. |

Operações com rede e arquivos não seguram o lock global de estado. A abertura de webviews ocorre sem esse lock. O Talk guarda no máximo oito amostras de até 512 KiB, reutilizáveis por 15 s. A mudança dispara evento e o reenvio periódico a partir de 120 s recupera eventos perdidos. A troca de geração ou o bloqueio invalida amostras antigas. O WhatsApp mantém as alterações pendentes em caso de falha de escrita e espaça as tentativas. A conversão para URL de objeto na tela exige liberar a URL após o uso.

### Privacidade e plataformas

O assistente usa `http://127.0.0.1:11434`, sem proxy, redirecionamento ou download. Filtra metadados remotos, confere o modelo disponível e limita os tamanhos das respostas. O limite de entrada é de 6.000 caracteres e até 20 mensagens recentes de texto. A confiança na instalação local é necessária. O Papeo não grava uma transcrição do pedido nem envia a resposta por conta própria.

Referências de integração para [modelos disponíveis](https://docs.ollama.com/api/tags), [metadados do modelo](https://docs.ollama.com/api/show), [geração local](https://docs.ollama.com/api/generate), [configuração do Ollama](https://docs.ollama.com/faq) e [mensagens do Nextcloud Talk](https://nextcloud-talk.readthedocs.io/en/latest/chat/).

A interface e o núcleo são comuns a macOS e Windows. O armazenamento de credenciais e o motor dos sites seguem os mecanismos de cada plataforma. Verificação cruzada não executa os aplicativos.

## Tarefas

1. [x] Corrigir o agrupamento e o tratamento de gravações incompletas. Reduzir trabalho em buscas, listas, mídia e carregamento (R1, R2).
2. [x] Ampliar o catálogo e os atalhos de mensagens, sem conceder permissões aos sites (R3).
3. [x] Reunir leitores de e-mail, filtros, histórico, modelos, controle da identidade e revisão de envios (R4–R6).
4. [x] Integrar pendências, contatos, pesquisa, espaços e ações do Talk (R7–R9).
5. [x] Oferecer as quatro operações opcionais do assistente local (R10).
6. [x] Cobrir identidade, teclado e temas com verificações locais (R11–R12).
7. [ ] Concluir revisão e confirmar os roteiros abaixo nos aplicativos instalados antes de publicar.

## Verificação

| Req. | Evidência local | macOS | Windows |
|---|---|---|---|
| R1 | `tests/mail-threads.test.mjs` e testes Rust do armazenamento, união e recuperação | falha de disco pendente | falha de disco pendente |
| R2 | `pnpm perf:ui`, IMAP simulado, testes do índice, blocos e salas recentes, 500 itens sintéticos por leitor | medir no aparelho | medir no aparelho |
| R3 | `social.rs`, `tests/communication.test.mjs`, catálogo e favoritos no simulador | login pendente | login pendente |
| R4–R6 | `tests/communication.test.mjs`, testes de agenda e mensagens, simulação com três contas, modelo e alerta de anexo | IMAP/SMTP pendentes | IMAP/SMTP pendentes |
| R7–R9 | Simulação de prazo e vínculo, busca, restauração de três painéis, alteração, exclusão e servidor sem suporte. Testes Rust do Talk. | contas reais pendentes | contas reais pendentes |
| R10 | Testes de contrato e interface simulada com modelo ausente, sucesso e cancelamento | Ollama real pendente | Ollama real pendente |
| R11 | Testes de revisão, identidade, aliases, gerações, PIN e modo. `tests/capabilities.test.mjs`. | cofre e janelas pendentes | cofre e janelas pendentes |
| R12 | Chromium local com contas fictícias. Três larguras, três temas, foco e console. | WKWebView pendente | WebView2 pendente |

Consulte o [guia de uso](../../COMUNICACAO.md). O aceite nativo inclui duas contas homônimas, uma caixa offline, recriação da pasta durante uma ação, edição em outra janela, falta de espaço entre blocos e manifesto, queda de conexão depois de enviar, privacidade ao bloquear e desbloquear, autenticação adicional em sites e recuperação de mídia após hibernação.
