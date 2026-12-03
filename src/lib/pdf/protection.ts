// PDF protegido por senha (spec 46): o que o `/P` permite e por quê não.
// As permissões são uma cortesia ao autor do arquivo, não uma barreira: as
// mensagens não prometem o contrário.

import type { PdfPermissions, PdfProtection } from "../api";
import { tk } from "../i18n.svelte";
import type { Tool } from "./editor.svelte";

export type PdfPerm = keyof Omit<PdfPermissions, "printHigh">;

/** A ação é permitida (sem proteção ou liberado como dono, tudo é). */
export function can(protection: PdfProtection | null | undefined, perm: PdfPerm): boolean {
  if (!protection || protection.owner) return true;
  const p = protection.permissions;
  if (perm === "fill") return p.fill || p.annotate;
  if (perm === "assemble") return p.assemble || p.modify;
  return p[perm];
}

/** Motivo de uma ação desativada (R8), para o `title` e o aviso. */
export const PERM_REASON: Record<PdfPerm, string> = {
  print: tk("O autor deste PDF não permite imprimir. A senha de dono libera."),
  copy: tk("O autor deste PDF não permite copiar o texto. A senha de dono libera."),
  annotate: tk("O autor deste PDF não permite anotar. A senha de dono libera."),
  fill: tk("O autor deste PDF não permite preencher o formulário. A senha de dono libera."),
  modify: tk("O autor deste PDF não permite alterar o conteúdo. A senha de dono libera."),
  assemble: tk("O autor deste PDF não permite montar páginas. A senha de dono libera."),
};

/** Permissão de que cada ferramenta precisa (`select` não precisa de nada). */
export function toolPerm(tool: Tool): PdfPerm | null {
  switch (tool) {
    case "select":
      return null;
    case "text":
    case "retext":
    case "erase":
    case "stamp":
      return "modify";
    default:
      return "annotate";
  }
}

/** Código de erro `permX` do backend → permissão. */
export function permOfCode(code: string): PdfPerm | null {
  const m = /^perm(Print|Copy|Annotate|Fill|Modify|Assemble)$/.exec(code);
  return m ? (m[1].toLowerCase() as PdfPerm) : null;
}

/** Nome do algoritmo para a pessoa. */
export function algorithmName(algorithm: string): string {
  switch (algorithm) {
    case "rc4-40":
      return "RC4 40 bits";
    case "rc4-128":
      return "RC4 128 bits";
    case "aes-128":
      return "AES 128 bits";
    case "aes-256":
      return "AES 256 bits";
    default:
      return "?";
  }
}
