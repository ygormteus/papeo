// Notas de versão embutidas no app, para mostrar "o que mudou" depois de
// atualizar sem depender da internet: `release-notes/<versão>.md` (português)
// e `release-notes/en/<versão>.md` (inglês, spec 20). Sem a versão em
// inglês, vale a em português.
import { noteVersions } from "./noteVersions";

const bundled = import.meta.glob(["../../release-notes/*.md", "../../release-notes/en/*.md"], {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

export type NotesLang = "pt" | "en";

const path = (version: string, lang: NotesLang) =>
  lang === "en" ? `../../release-notes/en/${version}.md` : `../../release-notes/${version}.md`;

export function bundledNotes(version: string, lang: NotesLang = "pt"): string | null {
  return bundled[path(version, lang)] ?? bundled[path(version, "pt")] ?? null;
}

/** Notas embutidas até `upTo` (inclusive), da mais nova para a mais antiga. */
export function notesHistory(upTo: string, lang: NotesLang = "pt"): { version: string; notes: string }[] {
  return noteVersions(upTo).map((version) => ({ version, notes: bundledNotes(version, lang)! }));
}
