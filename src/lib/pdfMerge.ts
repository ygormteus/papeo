// "Juntar PDFs…" com arquivos protegidos (spec 46 R20): pede a senha de cada
// PDF cifrado escolhido, na ordem; cancelar desiste do conjunto inteiro.

import { sheetApi } from "./api";
import { t } from "./i18n.svelte";
import { passwordAsk } from "./pdfPassword.svelte";

/** Nome do arquivo de um código `prefixo:<nome>`, ou `null`. */
function fileOf(e: unknown, prefix: string): string | null {
  const s = String(e);
  return s.startsWith(prefix) ? s.slice(prefix.length) : null;
}

/** Junta os PDFs escolhidos; erros que não são de senha sobem. */
export async function mergeWithPasswords(): Promise<void> {
  let next: string | null;
  try {
    await sheetApi.mergePdfs();
    return;
  } catch (e) {
    next = fileOf(e, "mergePassword:");
    if (next === null) throw e;
  }
  let failure: unknown = null;
  while (next !== null) {
    const name: string = next;
    next = null;
    const ok = await passwordAsk.ask({
      title: t("PDF protegido"),
      message: t("“{name}” pede uma senha para abrir.", { name }),
      label: t("Senha"),
      confirm: t("Continuar"),
      check: async (password) => {
        try {
          await sheetApi.mergePdfs(password);
          return null;
        } catch (e) {
          if (fileOf(e, "mergeWrongPassword:") !== null) return t("Senha incorreta.");
          // O próximo arquivo com senha abre outro pedido.
          next = fileOf(e, "mergePassword:");
          if (next === null) failure = e;
          return null;
        }
      },
    });
    if (!ok) {
      await sheetApi.mergePdfs(undefined, true).catch(() => {});
      return;
    }
  }
  if (failure !== null) throw failure;
}
