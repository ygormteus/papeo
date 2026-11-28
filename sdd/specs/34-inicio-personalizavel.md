# 34 — Início personalizável

- **Estado:** implementada
- **Versão:** 0.19.0
- **Relacionadas:** 07, 17, 33

## Problema

O Início mostra sempre os mesmos cartões, na mesma ordem. Quem não usa
e-mail no Papeo, não quer ver downloads ou prefere as tarefas no alto não
tem como ajustar a tela.

## Fora do escopo

- Arrastar e soltar: a ordem muda por botões "subir" e "descer".
- Esconder os avisos (memória alta, conta desconectada, site mudou) e o
  cartão de boas-vindas sem contas: avisam de problema ou guiam o começo.
- Esconder a saudação e o resumo da barra do topo.
- Tamanho, colunas ou cartões novos.
- Layout diferente por modo (trabalho/pessoal) ou por computador: a escolha
  vai no backup como as outras configurações.

## Requisitos

- **R1.** O Papeo deve permitir mostrar ou esconder, e pôr em qualquer
  ordem, estes cartões do Início: Resumo do silêncio, Tempo de uso, Para
  hoje, E-mail, Conversas recentes e Downloads recentes.
- **R2.** Sem escolha feita (instalação nova ou arquivo antigo), o Papeo
  deve mostrar todos os cartões na ordem atual: silêncio, tempo de uso,
  para hoje, e-mail, conversas recentes, downloads.
- **R3.** O Início deve ter, no fim, o link "Personalizar o Início", que abre
  um modal com um interruptor por cartão, botões "Subir" e "Descer" em cada
  linha e "Restaurar padrão". Cada mudança vale na hora.
- **R4.** Configurações → Geral deve ter a linha "Início" com o botão
  "Personalizar…", que abre o mesmo modal; a busca das Configurações acha a
  linha.
- **R5.** Um cartão escondido não deve ser montado: não busca dados nem
  ocupa espaço. As regras próprias de cada cartão continuam (o tempo de uso
  só aparece com a opção ligada; o resumo do silêncio, só depois de um
  silêncio; os demais, só com conteúdo).
- **R6.** Os botões do modal devem funcionar pelo teclado e ter nome
  acessível com o cartão ("Subir Conversas recentes"); "Subir" no primeiro
  e "Descer" no último ficam desabilitados.
- **R7.** Se o arquivo trouxer um cartão desconhecido (de versão mais nova)
  ou repetido, então o Papeo deve ignorá-lo, sem perder o resto da
  configuração; cartão conhecido ausente da ordem entra na posição padrão.
- **R8.** A escolha deve ir no backup e voltar na restauração, como as
  outras configurações.

## Perguntas

- [x] Troca de ordem já nesta versão: sim (usuário, 2026-11-28).

## Design

- **Módulos:**
  - `papeo_core::settings`: `HOME_CARDS` (ids em texto, na ordem padrão:
    `silence`, `usage`, `today`, `mail`, `recent`, `downloads`);
    `Settings.home_order: Vec<String>` e `Settings.home_hidden:
    Vec<String>`; `sanitized()` tira desconhecidos e repetidos (R7).
    Texto, não enum: um id novo não quebra a leitura em versão anterior
    (arquitetura §6).
  - `commands::set_preferences`: aceita `homeOrder` e `homeHidden`.
  - Interface: `homeCards.ts` (ordem efetiva: a salva e, depois, os ids
    que faltam na posição padrão); `HomeCustomize.svelte` (modal);
    `Home.svelte` renderiza os cartões pela ordem efetiva, pulando os
    escondidos; `Settings.svelte` (Geral) abre o mesmo modal;
    `settingsIndex.ts`; textos em `pt` e `en`.
- **Dados persistidos:** os dois campos em `Settings` (`serde(default)`,
  vazios = padrão), dentro do `services.json` e do backup. Teste lendo
  arquivo antigo e arquivo com id desconhecido.
- **Comandos e permissões:** nenhum comando novo; `set_preferences` já
  está na capability `default`.
- **Concorrência:** só `state.update` do `set_preferences`; nada novo em
  thread nem lock.
- **Segurança e privacidade:** nada novo em disco além de dois campos de
  preferência; nada na rede; sites não alcançam.
- **Plataformas:** iguais.

## Tarefas

1. [x] `HOME_CARDS`, campos e `sanitized` (R2, R7, R8) — testes de arquivo
   antigo, desconhecido e repetido.
2. [x] `set_preferences`, `api.ts`, `devMock.ts` (R3).
3. [x] `homeCards.ts` com teste da ordem efetiva (R2, R7).
4. [x] `Home.svelte` pela ordem; modal; linha em Geral (R1, R3–R6) — mock e
   matriz visual.
5. [x] `arquitetura.md` (§5 `Settings`) e `docs/CONTEXTO.md`.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1, R3, R5, R6 | mock (`?uso`): esconder Tempo de uso tira o cartão; subir Downloads até o topo reordena; "Subir" no primeiro e "Descer" no último desabilitados; Enter em "Descer Tempo de uso" mantém o foco no botão; "Restaurar padrão" volta à ordem padrão (`work/visual/inicio-*.png`, 1280/420, claro/escuro) | não verificado no app | não verificado |
| R2, R7 | `tests/home-cards.test.mjs` (ordem efetiva, faltantes na posição padrão) e teste em `settings.rs` (arquivo antigo, id desconhecido e repetido) | ✓ (testes) | ✓ (testes) |
| R4 | mock: Geral → "Início" → "Personalizar…" abre o modal; `tests/settings-index.test.mjs` | não verificado no app | não verificado |
| R8 | campos em `Settings` (`services.json` e backup); a restauração traz os do backup (só `updates`, `lock` e `usage_tracking` ficam deste computador) | não verificado | não verificado |
