# 63 — Anexos recolhidos no editor de e-mail

- **Estado:** implementada (pedido do usuário, 2026-12-30; conferência no app nativo pendente)
- **Versão:** 0.32.0
- **Relacionadas:** 09 (leitor de e-mail), 32 (janela separada), 42
  (anexos indisponíveis ao encaminhar)

## Problema

Com muitos arquivos anexados, a lista do editor quebra em quantas linhas
precisar e tira esse espaço do campo de texto, que encolhe até o mínimo.

## Fora do escopo

- Coluna lateral de anexos e miniaturas.
- Mudar o limite de 25 MB, o envio ou o que o rascunho guarda.

## Requisitos

- **R1.** Enquanto todos os anexos couberem em uma linha, o editor deve
  mostrá-los todos, sem resumo.
- **R2.** Quando não couberem, o editor deve mostrar uma linha só: a
  quantidade, o tamanho somado sobre o limite, os primeiros anexos que
  couberem, "+N" com os que ficaram de fora e "Mostrar todos". Anexo novo
  ou retirado atualiza a linha, sem abrir a lista.
- **R3.** Quando a pessoa escolher "Mostrar todos", o editor deve abrir a
  lista completa com altura limitada e rolagem própria, e oferecer "Mostrar
  menos" e "Remover todos".
- **R4.** Se houver anexo indisponível junto de outros, então a linha
  recolhida deve dizer quantos são; escolher o aviso abre a lista, que
  mostra a razão de cada um.
- **R5.** Quando a pessoa escolher "Remover todos", o editor deve pedir
  confirmação e só então tirar todos, inclusive os indisponíveis. Enquanto
  um anexo é lido ou o e-mail é enviado, o botão fica desligado.
- **R6.** Anexo que não aparece na linha recolhida não deve receber o foco
  do teclado; ao tirar um anexo, o foco deve continuar na lista ou, sem
  anexos, ir para o texto.
- **R7.** O mesmo deve valer na janela separada do editor.
- **R8.** Se a janela não tiver altura para o texto e a lista aberta, então
  o editor deve rolar inteiro, sem a lista cobrir o campo de texto.

## Perguntas

- [x] Incluir "Remover todos"? Sim (Ygor, 2026-12-30).

## Design

- **Módulos:** `src/lib/mail/MailAttachments.svelte` (a lista, tirada do
  `MailComposer.svelte`, que segue dono dos arquivos e da confirmação) e
  `src/lib/mail/attachments.ts` (quantos cabem, puro). As larguras são
  medidas na tela; os escondidos continuam na página com
  `visibility: hidden`, fora do foco e do leitor de tela.
- **Dados persistidos, comandos, concorrência:** nada muda. Aberta ou
  recolhida é estado do editor e não é guardado.
- **Segurança e privacidade:** nada muda.
- **Plataformas:** igual nas duas.

## Tarefas

1. [x] Conta de quantos cabem (R1, R2) — `tests/mail-attachments.test.mjs`.
2. [x] Lista recolhida, aberta e "Remover todos" (R1–R8) — mock no navegador.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | mock no Chromium, 2026-12-30: 2 anexos em 1000 px, sem resumo | não verificado | não verificado |
| R2 | `tests/mail-attachments.test.mjs`; mock no Chromium, 2026-12-30: 14 anexos em 1000 e 420 px, claro e escuro; anexar e tirar mantêm a linha | não verificado | não verificado |
| R3 | mock no Chromium, 2026-12-30: lista aberta com rolagem, 1000 e 420 px | não verificado | não verificado |
| R4 | mock no Chromium, 2026-12-30: 8 anexos e 2 indisponíveis, 1000 e 420 px | não verificado | não verificado |
| R5 | mock no Chromium, 2026-12-30: cancelar com Esc e confirmar; botão desligado durante leitura e envio só conferido no código | não verificado | não verificado |
| R6 | mock no Chromium, 2026-12-30: Tab, tirar o primeiro, tirar o último, cancelar e confirmar | não verificado | não verificado |
| R7 | mock no Chromium, 2026-12-30: conferido em `#compose` (a janela); o painel do leitor usa o mesmo componente e não foi aberto | não verificado | não verificado |
| R8 | mock no Chromium, 2026-12-30: 420×640 e 1000×400, lista aberta | não verificado | não verificado |
