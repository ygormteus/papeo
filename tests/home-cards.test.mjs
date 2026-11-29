// Ordem efetiva dos cartões do Início (`src/lib/homeCards.ts`, spec 34).
// `pnpm test`.
const { HOME_CARDS, homeOrder, shownCards, moveCard } = await import("../src/lib/homeCards.ts");

const failures = [];
const same = (a, b, msg) => JSON.stringify(a) === JSON.stringify(b) || failures.push(`${msg}: ${JSON.stringify(a)}`);

// R2: sem escolha, a ordem padrão.
same(homeOrder([]), [...HOME_CARDS], "padrão");
same(homeOrder(), [...HOME_CARDS], "sem campo");
// Ordem salva completa vale como está.
const full = ["docs", "downloads", "recent", "mail", "today", "usage", "silence"];
same(homeOrder(full), full, "ordem completa");
// R7: desconhecido e repetido saem; o que falta entra depois do vizinho padrão.
same(homeOrder(["mail", "novo", "mail", "silence"]), ["mail", "recent", "downloads", "docs", "silence", "usage", "today"], "faltantes");
same(homeOrder(["recent", "usage"]), ["silence", "recent", "downloads", "docs", "usage", "today", "mail"], "parcial");
// Cartão novo (de uma versão futura) que falta entra logo após o anterior.
same(homeOrder(["silence", "today", "mail", "recent", "downloads"]), ["silence", "usage", "today", "mail", "recent", "downloads", "docs"], "usage volta no lugar");
same(homeOrder(["usage", "today", "mail", "recent", "downloads"]), ["silence", "usage", "today", "mail", "recent", "downloads", "docs"], "primeiro volta no começo");
// Escondidos não entram.
same(shownCards([], ["mail", "x"]), ["silence", "usage", "today", "recent", "downloads", "docs"], "escondidos");
// Subir/descer, com as pontas paradas.
same(moveCard([...HOME_CARDS], "usage", -1), ["usage", "silence", "today", "mail", "recent", "downloads", "docs"], "subir");
same(moveCard([...HOME_CARDS], "silence", -1), [...HOME_CARDS], "subir o primeiro");
same(moveCard([...HOME_CARDS], "docs", 1), [...HOME_CARDS], "descer o último");

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("cartões do Início ok");
