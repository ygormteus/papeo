// Cartões do Início que a pessoa mostra, esconde e reordena (spec 34). Os
// ids seguem `HOME_CARDS` de `papeo_core::settings`, na ordem padrão.
// Sem runas nem `t()`: roda também no Node (`tests/home-cards.test.mjs`).

export const HOME_CARDS = ["silence", "usage", "today", "mail", "recent", "downloads", "docs"] as const;
export type HomeCard = (typeof HOME_CARDS)[number];

// Chaves em português (catálogo i18n): traduza com `t(...)` ao exibir.
const tk = (pt: string): string => pt;

export const HOME_CARD_LABEL: Record<HomeCard, string> = {
  silence: tk("Resumo do silêncio"),
  usage: tk("Tempo de uso"),
  today: tk("Para hoje"),
  mail: tk("E-mail"),
  recent: tk("Conversas recentes"),
  downloads: tk("Downloads recentes"),
  docs: tk("Documentos recentes"),
};

const known = (id: string): id is HomeCard => (HOME_CARDS as readonly string[]).includes(id);

/** Ordem efetiva: a salva (só ids conhecidos, sem repetir) e, depois, cada
 *  cartão que faltar na posição padrão, logo após o vizinho que o precede. */
export function homeOrder(saved: readonly string[] = []): HomeCard[] {
  const order: HomeCard[] = [];
  for (const id of saved) if (known(id) && !order.includes(id)) order.push(id);
  HOME_CARDS.forEach((id, i) => {
    if (order.includes(id)) return;
    // Entra depois do último cartão padrão anterior que já está na lista.
    let at = 0;
    for (let j = i - 1; j >= 0; j--) {
      const k = order.indexOf(HOME_CARDS[j]);
      if (k >= 0) {
        at = k + 1;
        break;
      }
    }
    order.splice(at, 0, id);
  });
  return order;
}

/** Cartões a montar, na ordem, sem os escondidos. */
export function shownCards(saved: readonly string[] = [], hidden: readonly string[] = []): HomeCard[] {
  return homeOrder(saved).filter((id) => !hidden.includes(id));
}

/** Troca o cartão de lugar com o vizinho (`by`: -1 sobe, +1 desce). */
export function moveCard(order: readonly HomeCard[], id: HomeCard, by: -1 | 1): HomeCard[] {
  const next = [...order];
  const i = next.indexOf(id);
  const j = i + by;
  if (i < 0 || j < 0 || j >= next.length) return next;
  [next[i], next[j]] = [next[j], next[i]];
  return next;
}
