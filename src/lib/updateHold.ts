// "Há algo escrito ou anexado e ainda não enviado" nesta janela: enquanto
// houver, o Papeo não instala uma atualização sozinho (spec 10, R11). Cada
// tela que guarda texto por enviar informa a sua parte por `holdUpdate`; o
// backend só fica sabendo quando o conjunto passa de vazio a ocupado ou
// volta. Puro (o envio é injetado), testado em `tests/update-hold.test.mjs`.
//
// Os avisos saem um de cada vez, na ordem: o comando do backend é
// assíncrono, e um "solto" que chegasse depois de um "segurando" deixaria
// a atualização passar com texto escrito. Mudanças no mesmo instante (um
// efeito que solta e segura de novo) viram um aviso só, ou nenhum.

export function createUpdateHold(send: (hold: boolean) => unknown, options: { reset?: boolean } = {}) {
  const reasons = new Set<string>();
  // O último aviso mandado; `null` depois de um que falhou (o backend pode
  // não ter ficado sabendo: a próxima mudança manda de novo).
  let sent: boolean | null = false;
  let scheduled = false;
  let queue: Promise<unknown> = Promise.resolve();
  const post = (hold: boolean) => {
    queue = queue
      .then(() => send(hold))
      .catch(() => {
        sent = null;
      });
  };
  // Página recarregada: o que a anterior segurava não vale mais (o backend
  // guarda por webview). Vai na mesma fila, antes de qualquer aviso novo.
  if (options.reset) post(false);
  const flush = () => {
    scheduled = false;
    const now = reasons.size > 0;
    if (now === sent) return;
    sent = now;
    post(now);
  };
  return (key: string, on: boolean) => {
    if (on) reasons.add(key);
    else reasons.delete(key);
    if (scheduled) return;
    scheduled = true;
    queueMicrotask(flush);
  };
}
