<p align="center">
  <img src="assets/logo.svg" width="96" alt="Logo do Papeo">
</p>

<h1 align="center">Papeo</h1>

<p align="center">
  <b>WhatsApp, Telegram, Discord e outros sites num só aplicativo.</b><br>
  Para Mac e Windows. Grátis e de código aberto.
</p>

<p align="center">
  <b>Português</b> · <a href="README.en.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/ygormteus/papeo/releases/latest"><b>⬇️ Baixar o Papeo</b></a>
</p>

![Tela inicial do Papeo](assets/screenshots/inicio-claro.png)

## Para que serve

Em vez de deixar várias abas abertas no navegador, você junta tudo numa janela só:

- 💬 **WhatsApp, Telegram, Discord, Slack, Teams e Nextcloud Talk** prontos para usar — e qualquer outro site que você quiser.
- ✉️ **Gmail, Outlook e outros e-mails**, pelo site (webmail) ou pelo **leitor de e-mail do Papeo** (IMAP): mais leve, com pastas, busca, anexos, rascunhos e editor com negrito, listas, cores e links.
- 🗨️ **Nextcloud Talk** também no leitor do Papeo, sem carregar o site inteiro. O **WhatsApp** tem um leitor parecido, ainda experimental.
- 📥 **Central de comunicação**: caixas de e-mail reunidas, pendências, contatos e pesquisa nos leitores.
- 📄 **Documentos**: abra e edite planilhas do Excel, documentos do Word e PDFs, inclusive os que estão no seu Nextcloud.
- ✅ **Tarefas, lembretes e anotações** ligados às conversas.
- 🪟 **Tela dividida** com duas ou três contas (o WhatsApp e o e-mail, por exemplo). Ou abra uma conta numa **janela separada**, para outro monitor.
- 👥 **Mais de uma conta** do mesmo aplicativo, por exemplo um WhatsApp **Pessoal** e outro do **Trabalho**, cada um com seu login.
- 🔔 **Notificações** do próprio computador, com contador de mensagens não lidas (também com a barra lateral recolhida) — e dá para **responder direto na notificação**.
- 💭 **Mini janela** no ícone da barra (Mac) ou da bandeja (Windows): leia as últimas conversas e responda sem abrir o app.
- 🌙 **Não perturbe**: silencia tudo por 1 hora, 8 horas ou num horário fixo (ex.: das 22h às 7h).
- 🔒 **Bloqueio com Touch ID** (Mac) ou **Windows Hello**, para ninguém ler suas conversas.
- 🧊 **Economia de memória**: contas que você não está usando podem "dormir".

## Como instalar

### 1. Baixe o arquivo certo

Abra a [página de download](https://github.com/ygormteus/papeo/releases/latest) e escolha:

| Seu computador | Arquivo |
|---|---|
| Mac (chip Apple ou processador Intel) | o que termina em `universal.dmg` |
| Windows 10 ou 11 | o que termina em `setup.exe` |

### 2. Instale

**No Mac**

1. Abra o arquivo `.dmg` e arraste o **Papeo** para a pasta **Aplicativos**.
2. Abra o Papeo. Na primeira vez, o Mac vai avisar que não conhece o desenvolvedor — é normal, porque o Papeo ainda não tem a assinatura paga da Apple.
3. Vá em **Ajustes do Sistema → Privacidade e Segurança**, desça até a mensagem sobre o Papeo e clique em **Abrir Mesmo Assim**.

<details>
<summary>Apareceu "o Papeo está danificado e não pode ser aberto" ou a atualização falhou com "Read-only file system"?</summary>

É uma trava do Mac para arquivos baixados da internet. Abra o aplicativo **Terminal**, cole a linha abaixo e aperte Enter:

```sh
xattr -dr com.apple.quarantine /Applications/Papeo.app
```

Depois abra o Papeo normalmente.
</details>

**No Windows**

1. Abra o arquivo `setup.exe`. Ele instala sem pedir senha de administrador.
2. Se aparecer **"O Windows protegeu o computador"**, clique em **Mais informações → Executar assim mesmo**.

Mac: macOS 14 (Sonoma) ou mais novo. Windows: 10 ou 11.

## Primeiros passos

### Adicione suas contas

Clique em **Adicionar serviço**, escolha WhatsApp, Telegram, Discord, Slack, Teams, Nextcloud Talk, Gmail, Outlook, **Outro e-mail** ou **Outro site**, e clique em **Continuar**. Depois faça login como faria no navegador (no WhatsApp, leia o QR code com o celular).

No **Outlook**, escolha ao adicionar se a conta é pessoal (Outlook.com, Hotmail) ou de trabalho/escola (Microsoft 365); para receber avisos, ligue **Configurações → Geral → Notificações** no próprio Outlook.

Para e-mails fora do Gmail e do Outlook (contas do seu provedor ou domínio), escolha **Outro e-mail**.

Nas contas de e-mail e no Nextcloud Talk, escolha em **Abrir como**:

- **Site:** como no navegador, com o login de sempre. No Gmail, para receber avisos de e-mails novos, ligue **Configurações → Notificações da área de trabalho** dentro do próprio Gmail.
- **Leitor do Papeo:** bem mais leve, porque não carrega o site. No e-mail, informe o servidor IMAP e a senha (no Gmail, uma [senha de app](https://myaccount.google.com/apppasswords)); o Papeo já sugere o servidor dos provedores mais comuns. No Talk, clique em **Conectar ao Talk** e aprove o acesso no navegador. Quando precisar, **Abrir no site** mostra a página completa.

![Janela de adicionar serviço](assets/screenshots/adicionar.png)

Também há atalhos para Instagram Direct, Messenger, LinkedIn, Meta Business Suite, Google Chat, Bluesky e Element. Eles abrem o site oficial, e cada provedor decide se o site funciona dentro do aplicativo.

Para ter **duas contas do mesmo aplicativo**, é só adicionar de novo (ou botão direito → **Adicionar outra conta**). Dica: dê nomes como "Pessoal" e "Trabalho" para não confundir.

### E-mail no leitor do Papeo

Com a conta aberta no leitor, você tem as pastas do servidor, busca, filtros (não lidas, com estrela, com anexo), arquivar, mover, marcar como spam e responder ou encaminhar, sem carregar o site.

![Leitor de e-mail do Papeo](assets/screenshots/leitor-email.png)

Também dá para:

- **Procurar com filtros** (de, para, assunto e período), na pasta aberta ou nas outras.
- **Adiar** uma mensagem: ela sai da lista e volta ao topo na hora escolhida, com o Papeo aberto.
- **Responder a um convite** de reunião. **Adicionar à agenda** abre o evento no programa de calendário do computador, e **Criar lembrete** cria uma tarefa.
- **Criar, renomear e excluir pastas** e esvaziar a Lixeira e o Spam, pelo menu **⋯** da pasta. Esvaziar apaga para sempre.
- Criar **Regras** para mover ou marcar os e-mails novos. Elas funcionam com o Papeo aberto e nunca excluem nada.
- **Enviar por outro endereço** seu, cadastrado em **Meus endereços**, se o provedor permitir.
- **Ler e-mail sem rede**: ligue em **Configurações → Geral → E-mail** para guardar as mensagens cifradas no computador.

Em **Escrever**, arraste arquivos para anexar ou cole uma imagem no meio do texto. A barra de formatação tem tamanho da letra, negrito, itálico, sublinhado, cor, listas, citação, alinhamento e link. A assinatura (também formatada) fica em **Assinatura**, e o envio pode ser desfeito por alguns segundos (**Configurações → Geral → Desfazer envio**).

Em **Mais opções**, você pode agendar o envio ou pedir um lembrete se ninguém responder. O e-mail agendado sai com o Papeo aberto.

![Editor de e-mail com formatação](assets/screenshots/editor-email.png)

### WhatsApp no leitor do Papeo (experimental)

Ao adicionar o WhatsApp, escolha **Abrir como → Leitor do Papeo**. Ele conversa direto com o WhatsApp, sem carregar o site, e gasta menos memória. Você o vincula como um aparelho conectado, pelo QR code ou por um código.

![Leitor de WhatsApp do Papeo](assets/screenshots/leitor-whatsapp.png)

Dá para enviar e receber fotos, documentos e mensagens de voz, responder citando, etiquetar mensagens e **transcrever áudios no próprio computador**. Antes de transcrever, baixe o modelo em **Configurações → Geral → Transcrição de áudio**.

**É um cliente não oficial.** Se preferir o WhatsApp Web, use **Abrir no site**.

### Central de comunicação

O botão **Central de comunicação**, na barra de cima, reúne o que precisa da sua atenção nos leitores:

- **Caixa unificada**, com as contas de e-mail que você escolher;
- **Pendências**, para lembrar de responder ou de cobrar um retorno;
- **Buscar nos leitores**, **Contatos**, **Envios** e **Espaços de trabalho**.

![Central de comunicação com a caixa unificada](assets/screenshots/central.png)

Há também um **assistente local** opcional para resumir, traduzir ou sugerir respostas, com o Ollama instalado no seu computador. Veja [como usar a Central e o assistente](COMUNICACAO.md).

### Duas ou três contas ao mesmo tempo

- **Tela dividida:** arraste uma conta da barra lateral para a esquerda ou a direita do conteúdo, use o botão **Dividir a tela** na barra de cima ou o botão direito → **Abrir em tela dividida**. Arraste o divisor do meio para mudar o tamanho; **Fechar divisão** volta a uma conta só. Os painéis podem ficar lado a lado ou um sobre o outro.
- **Janela separada:** botão direito → **Abrir em janela separada** (ou o botão na barra de cima). A conta vai para uma janela própria, que dá para levar a outro monitor; fechar a janela devolve a conta à janela principal.

![Tela dividida com e-mail e Talk](assets/screenshots/tela-dividida.png)

### Personalize com o botão direito

Clique com o **botão direito** numa conta da barra lateral para mudar nome, cor e emoji, silenciar as notificações, colocar para dormir, mudar a ordem, abrir em tela dividida ou numa janela separada, ou remover.

![Menu do botão direito](assets/screenshots/menu.png)

### Ajuste do seu jeito

Em **Configurações** você escolhe o tema (claro, escuro ou preto total), o idioma (português ou inglês), o não perturbe, o bloqueio com senha, as assinaturas de e-mail, a pasta de downloads e se o Papeo abre junto com o computador.

![Tela de configurações](assets/screenshots/configuracoes.png)

### Responda sem abrir o app

Clique no ícone do Papeo na **barra de menus** (Mac, lá em cima) ou na **bandeja** (Windows, perto do relógio). Abre uma janelinha com as últimas conversas: escreva a resposta e aperte **Enter**. Com o botão direito no ícone aparece o menu com contas, não perturbe e bloqueio.

![Mini janela com as conversas recentes](assets/screenshots/mini-janela.png)

Nas notificações do WhatsApp e do Telegram também aparece **Responder**: digite ali mesmo e envie.

### Tarefas, lembretes e anotações

Conversando com alguém, clique no botão de **bloco de notas** na barra do topo (ou `⌘ ⇧ N` / `Ctrl Shift N`). Abre um painel ao lado da conversa, que continua à vista:

- **Nova tarefa:** escreva e, se quiser, escolha quando avisar (*Em 1 h*, *Hoje 18h*, *Amanhã 9h*…). Dá também para escrever a data no texto: "retornar orçamento **amanhã 15h**", "pagar boleto **dia 5**", "ligar **em 30 min**".
- A tarefa fica **ligada à conversa**: na hora marcada chega um lembrete, e um clique abre aquela conversa na conta certa. Para uma tarefa solta, tire o vínculo no ✕.
- **Repetir:** todo dia, dias úteis, toda semana ou todo mês.
- **Anotações:** um bloquinho por contato (preferências, combinados, histórico), salvo sozinho.

Tudo aparece também em **Tarefas** (barra lateral), no cartão **Para hoje** do Início, na janelinha da barra de menus e na busca (`⌘ K`). Nos lembretes, **Adiar 1 h** e **Concluir** funcionam direto na notificação.

### Planilhas, documentos e PDFs

Em **Documentos** (barra lateral), crie ou abra arquivos sem sair do Papeo:

- **Planilhas** do Excel (`.xlsx`), com fórmulas e várias abas;
- **Documentos** do Word (`.docx`), com estilos, tabelas e imagens, e a opção de exportar em PDF;
- **PDFs**: leia, anote, preencha formulários, coloque uma assinatura visual, organize páginas e junte arquivos. A assinatura visual não é uma assinatura digital.

![Planilha aberta no Papeo](assets/screenshots/planilha.png)

Com uma conta Nextcloud, **Arquivos** mostra as suas pastas na nuvem. O que você edita no Papeo é salvo de volta no servidor.

### Veja anexos antes de baixar

Em **Configurações → Arquivos → Anexos → Visualizar antes**, a planilha, o PDF, o documento ou a foto que alguém mandar abre numa janela do Papeo quando você clica, sem ir para a pasta de downloads. De lá:

- **Salvar** guarda na pasta de downloads;
- **Editar no Papeo** abre planilhas e documentos no editor do Papeo; PDFs abrem no leitor;
- **Abrir no app** abre no Excel, Word, leitor de PDF etc. para editar (o Papeo salva uma cópia na pasta de downloads antes, então o que você editar não se perde);
- fechar descarta o arquivo.

No Mac, a visualização é a mesma do Quick Look (barra de espaço no Finder) e mostra também Excel, Word e PowerPoint. No Windows, PDF e imagens aparecem na janela; Excel e Word vão pelo **Editar no Papeo** ou pelo **Abrir no app**. Outros tipos de arquivo são salvos direto, como antes.

No leitor de e-mail, os anexos aparecem no topo da mensagem: clique para ver, ou use o botão ao lado para salvar.

### Tema escuro

![Papeo no tema escuro](assets/screenshots/inicio-escuro.png)

## Sobre o uso de memória

Em **Configurações → Sistema → Memória**, escolha um perfil para os sites das contas.

- **Desempenho** é o padrão. Reabre os sites da última sessão e mantém os tempos que você escolheu.
- **Equilibrado** reabre até cinco sites automáticos e hiberna os que ficam 30 minutos sem uso.
- **Economia** carrega os sites automáticos quando você os abre, mantém até três e hiberna após 15 minutos sem uso.

Em **Serviços → Uso de memória**, marque **Sempre ativa** nas contas que precisam continuar avisando. Use **Sob demanda** para abrir um site apenas quando precisar dele e hibernar após um minuto sem uso. Em **Automática**, escolha um tempo próprio ou **Seguir perfil**. O tempo próprio substitui o tempo de inatividade do perfil. Os limites coletivos continuam valendo.

**Enquanto o site está hibernado, os avisos dele param.** Os leitores conectados de e-mail e Talk funcionam sem o site. O leitor de WhatsApp é experimental e só se conecta se você escolher vinculá-lo.

A **Meta de memória do Papeo** é opcional. Quando a estimativa passa da meta, o Papeo hiberna primeiro os sites automáticos há mais tempo sem uso. Ele preserva contas sempre ativas, telas em uso e atividades detectadas, como chamadas, reprodução, downloads e rascunhos. Isso pode deixar o consumo acima da meta. **Recarregar serviço pesado** continua valendo por conta.

No Windows com WebView2 compatível, o Papeo também pede ao navegador que reduza a memória dos sites ocultos sem suspender os scripts.
Em **Equilibrado** ou **Economia**, se o Windows continuar com pouca RAM disponível, o Papeo pode hibernar um site automático inativo por vez. Contas em uso, com rascunhos, mídia ou downloads ativos, sempre ativas ou com prazo personalizado ficam protegidas dessa antecipação.
Ao reabrir várias contas, o Papeo prioriza as fixas e ajusta a pausa de acordo com a resposta dos sites e a carga do computador. Os leitores configurados têm prioridade na pré-carga.
O [modo experimental com perfis WebView2](CONTRIBUTING.md) só afeta contas novas quando ativado explicitamente.

## Atalhos de teclado

| O que fazer | Mac | Windows |
|---|---|---|
| Ir para a tela inicial | `⌘ 0` | `Ctrl 0` |
| Ir para a conta 1, 2, 3… | `⌘ 1` … `⌘ 9` | `Ctrl 1` … `Ctrl 9` |
| Buscar uma conta | `⌘ K` | `Ctrl K` |
| Buscar em e-mails, conversas, documentos e tarefas | `⌘ ⇧ F` | `Ctrl Shift F` |
| Adicionar serviço | `⌘ N` | `Ctrl N` |
| Configurações | `⌘ ,` | `Ctrl ,` |
| Bloquear agora | `⌘ L` | `Ctrl L` |
| Tarefas e anotações da conversa | `⌘ ⇧ N` | `Ctrl Shift N` |
| Alternar trabalho e pessoal | `⌘ ⇧ M` | `Ctrl Shift M` |
| Aumentar / diminuir o zoom | `⌘ +` / `⌘ −` | `Ctrl +` / `Ctrl −` |
| Voltar o zoom a 100% | `⌘ ⇧ 0` | `Ctrl Shift 0` |

No **leitor de e-mail**: `?` mostra a lista de atalhos, `/` busca, `j`/`k` (ou as setas) andam na lista, `r` responde, `a` responde a todos, `f` encaminha, `e` arquiva, `#` apaga, `s` marca com estrela, `u` marca como não lida e `Esc` desfaz a seleção. No editor, `⌘ B`/`I`/`U` (Windows: `Ctrl`) formatam e `⌘ K` cria um link.

## Perguntas frequentes

**Minhas conversas passam pelo Papeo ou por algum servidor dele?**
O Papeo se conecta aos sites e servidores das suas contas. As conversas não passam por um servidor do Papeo. Os leitores podem guardar dados locais para abrir mais rápido ou trabalhar sem rede. Você controla a consulta de versões em **Configurações → Sistema**.

O assistente local só processa o trecho que você revisou e autorizou, usando o Ollama deste computador. [Veja os limites de privacidade e como usar](COMUNICACAO.md#experimente-o-assistente-local).

**Como atualizo?**
O Papeo confere a cada 2 horas se há versão nova. Quando houver, aparece **Atualizar e reiniciar** na barra lateral, com **Ver o que mudou** para conhecer as novidades antes. É só clicar; seus logins continuam. Depois de atualizar, o Papeo mostra uma vez o que mudou. Se preferir, escolha **Atualizar sozinho** em **Configurações → Sistema**.

**Não chegam notificações. O que faço?**
Confira se a conta não está dormindo (no leitor do Papeo, se não aparece "Senha recusada" no Início), se as notificações dela estão ligadas, se o **não perturbe** está desligado e se o computador permite notificações do Papeo.

**Uma conta aparece "desconectada".**
O login expirou. Abra a conta e entre de novo.

**Microfone ou câmera não funcionam.**
Clique com o botão direito na conta → **Personalizar…** e libere microfone e câmera. Confira também a permissão do sistema (Mac: **Ajustes → Privacidade e Segurança**; Windows: **Configurações → Privacidade**).

**Como passo para outro computador?**
Em **Configurações → Dados**, exporte o arquivo e importe no outro computador. Vão junto as contas, as preferências, as tarefas e as anotações; os logins e as senhas de e-mail não: entre de novo em cada conta.

**Como desinstalo e apago tudo?**
Antes de desinstalar, remova cada conta (botão direito → **Remover…**); isso apaga os logins daquele computador. Depois apague o aplicativo normalmente.

## Privacidade

- Cada conta fica **separada**, com seu próprio login.
- Remover uma conta **apaga** os dados dela do computador.
- Você escolhe o que aparece nas notificações: a mensagem inteira, só quem mandou, ou nada.
- O bloqueio esconde todas as conversas até você usar o Touch ID, a senha ou o Windows Hello.
- Dá para esconder a janela do Papeo em gravações e compartilhamentos de tela.
- Tarefas e anotações podem entrar no backup e na sincronização que você configurar. Os registros da Central de comunicação ficam só neste computador.
- No leitor do Papeo, o e-mail vai direto do seu computador para o servidor IMAP/SMTP, e o Talk direto para o servidor Nextcloud. As senhas ficam só neste computador (no Windows, no Gerenciador de Credenciais; no Mac, num arquivo que só o seu usuário lê), fora do backup e da sincronização. No Talk, o Papeo usa uma senha de app que você aprova no navegador: ele nunca vê a senha da sua conta.
- Imagens de fora nos e-mails ficam bloqueadas até você pedir, para o remetente não saber quando você abriu.

## Para desenvolvedores

Como compilar, testar e publicar versões: veja o [guia de contribuição](CONTRIBUTING.md).

## Quem fez

O Papeo é criado e mantido por **[Ygor Moura](https://github.com/ygormteus)**. Achou um problema ou tem uma ideia? [Abra um relato aqui](https://github.com/ygormteus/papeo/issues).

## Licença

[GPL-3.0](LICENSE): você pode usar, estudar, modificar e compartilhar o Papeo à vontade. Quem distribuir uma versão modificada precisa publicar o código dela também.

Inclui o [RNNoise](https://gitlab.xiph.org/xiph/rnnoise) (BSD-3-Clause, Xiph.Org e colaboradores), compilado para WebAssembly pelo [Jitsi](https://github.com/jitsi/rnnoise-wasm) (Apache-2.0), usado na limpeza das mensagens de voz. Licenças e origem em [`src-tauri/vendor/rnnoise`](src-tauri/vendor/rnnoise).

Inclui as fontes [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic) (The Noto Project Authors) e [Dancing Script](https://github.com/googlefonts/DancingScript) (The Dancing Script Project Authors), ambas sob a SIL Open Font License 1.1, usadas no texto e na assinatura gravados pelo editor de PDF. Licenças em [`crates/papeo-pdf/fonts`](crates/papeo-pdf/fonts).

## Integração contínua

O check `Qualidade` roda nos PRs e sob demanda no Linux. Verifica os tipos, os testes e o build da interface e os testes de `papeo-core`. Os autotestes de release continuam separados.
