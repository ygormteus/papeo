# 64 — Arrastar, colar e rodapé enxuto no editor de e-mail

- **Estado:** implementada; conferência no app nativo pendente (pedido do
  usuário, 2026-12-30)
- **Versão:** 0.32.0
- **Relacionadas:** 18 (rascunhos), 22 (assinatura formatada), 31
  (formatação), 41 (agendar envio), 51 (Nextcloud), 56 e 61
  (confirmações), 63 (anexos recolhidos), 65 (lembrete)

## Problema

No editor, arquivo arrastado e imagem colada se perdem sem aviso: só o botão
**Anexar** funciona. Quem quer mostrar uma captura no meio do texto não tem
como. E o rodapé tem até oito controles, quase todos de uso raro.

## Fora do escopo

- Redimensionar, recortar ou alinhar a imagem no editor.
- Imagem de endereço da internet no texto (continua fora).
- Colar formatação de outros programas (continua entrando só o texto).

## Requisitos

- **R1.** Quando a pessoa soltar arquivos sobre o editor, o Papeo deve
  anexá-los, com o mesmo limite e os mesmos avisos do botão **Anexar**.
  Enquanto arrasta, o editor mostra onde soltar.
- **R2.** Quando a pessoa colar arquivos copiados, o Papeo deve anexá-los.
- **R3.** Quando a pessoa colar uma imagem sem nome próprio (captura de tela,
  "copiar imagem") PNG, JPG, GIF ou WebP, o Papeo deve pô-la no texto, no
  lugar do cursor. Outro tipo de imagem vira anexo. Trecho recortado do
  próprio editor volta com o texto e, depois dele, as imagens.
- **R4.** Se o que foi copiado tiver texto e imagem juntos (planilha,
  documento), então o Papeo deve colar só o texto, como hoje.
- **R5.** O e-mail com imagem no texto deve sair com ela dentro da mensagem
  (não como link nem como anexo separado), e o rascunho reaberto deve
  mostrá-la no mesmo lugar, sem repeti-la nos anexos.
- **R6.** As imagens do texto devem contar, junto dos anexos, no limite de
  25 MB; o texto mantém o limite próprio sem contar as imagens.
- **R7.** O texto do e-mail só pode levar imagem embutida desses quatro
  tipos: endereço remoto, SVG ou outro conteúdo é retirado, no editor e de
  novo no envio.
- **R8.** Enquanto o e-mail é enviado ou fechado, soltar ou colar arquivo não
  muda o e-mail e não abre o arquivo na janela.
- **R9.** O rodapé deve mostrar **Enviar**, **Anexar**, **Mais opções** e
  **Descartar**. **Mais opções** reúne agendar envio, Nextcloud,
  confirmações e lembrete (spec 65).
- **R10.** Enquanto uma confirmação ou o lembrete estiver ligado, o editor
  deve mostrá-lo acima do rodapé, com um botão para desligar ali mesmo.
- **R11.** Quando a pessoa apertar Esc com **Mais opções** aberto, só o
  painel deve fechar, e o foco volta ao botão.

## Design

- **Módulos:** `MailComposer.svelte` (recebe o que foi solto ou colado; dono
  dos limites), `MailEditor.svelte` (separa texto, imagem e arquivo; insere a
  imagem), `mail/inlineImages.ts` (guarda as imagens fora do HTML enquanto se
  digita: o HTML do editor leva só um marcador, trocado pela imagem ao
  salvar, enviar ou passar para a janela), `mail/ComposeOptions.svelte` (Mais
  opções). No núcleo, `signature::sanitize_body_html` passa a aceitar imagem
  `data:` dos quatro tipos e `mailbox::draft_view` devolve as `cid:` do
  rascunho como `data:`.
- **Dados persistidos:** `Draft.body_html` pode levar imagens `data:` (espera
  do envio e agendados). Versão antiga do Papeo que leia esse arquivo envia o
  texto sem as imagens. O formato não muda.
- **Comandos e permissões:** nenhum comando novo.
- **Segurança e privacidade:** a lista fechada do ammonia continua; `img` só
  com `src` `data:` que declara um dos quatro tipos e tem base64 válido (o
  conteúdo da imagem não é examinado). A imagem que o HTML de um rascunho
  repete para num teto de 48 MB, e a que não couber fica como anexo.
- **Plataformas:** a janela do editor passa a desligar o tratamento nativo de
  soltar do Tauri, como as outras webviews (no Windows ele impede o soltar do
  HTML). Um arquivo solto fora do editor não navega a janela.

## Tarefas

1. [x] Colar e soltar (R1–R4, R8).
2. [x] Imagem no texto: editor, envio, rascunho e limites (R3, R5–R7).
3. [x] Mais opções (R9–R11).

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R8 | mock no navegador (o aviso **Solte para anexar** aparece e some, dois arquivos soltos entram na lista, o evento não chega à janela). Durante o envio: só leitura do código | não verificado | não verificado |
| R2, R3, R4 | `mail-inline-images.test`; mock (captura entra no cursor com até 700 px; PDF e imagem com nome viram anexos; planilha com imagem cola só o texto; imagem de endereço remoto não entra) | não verificado | não verificado |
| R5 | `body_images_go_inside_the_email_and_count_with_the_attachments`, `draft_images_go_back_to_the_text`; mock (o envio e o rascunho levam a imagem inteira, sem o marcador interno; reaberta, aparece no lugar). O primeiro teste só roda no Autoteste do GitHub | não verificado | não verificado |
| R6 | `embedded_size_ignores_text_that_looks_like_an_image` e o mesmo teste de envio de R5 | não verificado | não verificado |
| R7 | `body_images_are_embedded_only` | não verificado | não verificado |
| R9, R10, R11 | mock (1000, 460 e 420 px, claro e escuro, sem rolagem lateral; Tab passa pelas cinco opções; Enter marca a opção e não envia o e-mail; Esc fecha só o painel e devolve o foco; opção ligada aparece acima do rodapé e desliga ali) | não verificado | não verificado |
