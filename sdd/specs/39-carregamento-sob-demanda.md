# 39 — Carregamento sob demanda da interface

- **Estado:** implementada (conferência visual e no app nativo pendente)
- **Versão:** 0.23.0
- **Relacionadas:** 15 (fluidez), 20 (interface em inglês), 32 (janela
  separada), 35 (planilhas), 36 (leitor de PDF)

## Problema

A interface saía num pacote único de 825 KB de JavaScript. Todas as janelas
(principal, mini janela, barras de prévia e de anexo, PDF, planilha, leitor
e editor separados) baixavam e interpretavam o app inteiro, inclusive o
catálogo em inglês e todas as notas de versão. Isso atrasa a abertura de
cada janela e gasta memória à toa.

## Fora do escopo

- Mudança de comportamento ou de aparência: só a ordem e o momento do
  carregamento mudam (como na spec 15).
- Dividir `src/lib/api.ts`: `tests/capabilities.test.mjs` lê o arquivo como
  texto para conferir a ACL de cada comando.
- Memória dos sites (webviews `svc-*`).

## Requisitos

- **R1.** O Papeo deve carregar em cada janela só o código da tela que ela
  mostra (mini janela, barras de prévia e de anexo, leitor e editor
  separados, PDF, planilha, Documentos, janela principal).
- **R2.** Na janela principal, o Papeo deve carregar o leitor de e-mail, o
  leitor do Talk, Configurações, Tarefas, Documentos e os diálogos de conta,
  de e-mail, de personalizar e de "O que mudou" só quando aparecem pela
  primeira vez, ou antes disso, quando o app fica ocioso.
- **R3.** Depois de carregada, uma tela deve abrir na hora, sem piscar
  vazia.
- **R4.** O Papeo deve baixar o catálogo em inglês só quando o inglês for
  usado; a primeira tela de uma janela em inglês já deve aparecer em
  inglês.
- **R5.** Quando o idioma muda duas vezes seguidas enquanto o catálogo
  carrega, o Papeo deve ficar com o último idioma pedido.
- **R6.** O Papeo deve carregar as notas de versão embutidas só quando vai
  mostrá-las.
- **R7.** Se o carregamento de uma tela falhar, então o Papeo deve registrar
  o erro no console e tentar de novo na próxima vez que a tela aparecer.
- **R8.** O leitor de e-mail e as Configurações devem ficar divididos em
  componentes menores, sem mudança de comportamento, aparência, textos ou
  acessibilidade.

## Perguntas

Nenhuma.

## Design

- **Módulos:** `src/main.ts` escolhe a tela pela `__PAPEO_VIEW`/hash e a
  importa com `import()`; espera `i18nReady` antes de montar.
  `src/lib/lazy.svelte.ts`: `lazy(() => import(...))` devolve um objeto cujo
  `component` (reativo) começa `null`, dispara o carregamento na primeira
  leitura e depois devolve o componente; `preloadWhenIdle()` carrega os
  restantes, um por vez, com `requestIdleCallback`. `src/App.svelte` usa
  `<x.component …/>` (componente nulo não desenha nada).
  `src/lib/i18n.svelte.ts`: o catálogo `i18n/en` vem por `import()`;
  `current` só vira `en` depois de carregado (`wanted` guarda o último
  pedido). Notas de versão por `import()` em `App.svelte`.
  Divisão: `src/lib/mail/*.svelte` (leitor de e-mail) e
  `src/lib/settings/*.svelte` (seções de Configurações).
- **Dados persistidos:** nenhum.
- **Comandos e permissões:** nenhum. Os arquivos novos entram na capability
  `default` pelo teste de capabilities (pasta `src/`).
- **Concorrência:** só front-end.
- **Segurança e privacidade:** os pedaços vêm do próprio app
  (`script-src 'self'`); nada de rede.
- **Plataformas:** igual nos dois sistemas.

## Tarefas

1. [x] Telas por janela com `import()` (R1) — teste: `pnpm build` gera um
   pedaço por tela; soma dos pedaços da mini janela 133 KB (antes 825 KB).
2. [x] Telas e diálogos sob demanda na janela principal (R2, R3, R7) —
   teste: `pnpm build` (pedaço da janela principal 258 KB) e conferência no
   navegador (`pnpm dev`, `?demo`).
3. [x] Catálogo em inglês e notas sob demanda (R4–R6) — teste: `pnpm build`
   (pedaços `en-*.js` e `bundledNotes-*.js` separados); navegador em inglês.
4. [x] Divisão do leitor de e-mail e de Configurações (R8) — teste:
   `pnpm check/test/build` e conferência no navegador.

## Verificação

| Req. | Evidência | macOS | Windows |
|---|---|---|---|
| R1 | `pnpm build` (pedaços por tela) | — | ok no app 0.24.0 (2026-12-06, conferência manual I11) |
| R2 | `pnpm build`; navegador | — | ok no app 0.24.0 (2026-12-06, conferência manual I11) |
| R3 | navegador | — | ok no app 0.24.0 (2026-12-06, conferência manual I11) |
| R4 | `pnpm build`; navegador em inglês | — | ok no app 0.24.0 (2026-12-06, conferência manual I12) |
| R5 | revisão de código (`apply`/`wanted`) | — | — |
| R6 | `pnpm build` | — | — |
| R7 | revisão de código (`lazy`) | — | — |
| R8 | `pnpm check/test/build`; navegador | — | — |
| R1 (correção 2026-12) | Uma cadeia de ternários com `import()` em `src/main.ts` fazia o Vite anexar só o CSS do `App`: janelas fora a principal abriam sem os estilos próprios no app instalado (visto no documento `.docx` no macOS). Agora uma tabela de carregadores, um `import()` por tela; o plugin `papeo-css-reachable` (`vite.config.ts`) faz o `pnpm build` falhar se algum CSS gerado não for carregado por ninguém (falha com o `main.ts` antigo, passa com o novo) | pendente no app | pendente no app |
