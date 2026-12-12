import type { ServiceView } from "./api";

export function readerKind(kind: ServiceView["kind"]) {
  if (kind === "nextcloud") return "talk";
  if (kind === "whatsapp") return "whatsapp";
  return "mail";
}

export function needsReader(services: ServiceView[], reader: ReturnType<typeof readerKind>): boolean {
  return services.some((s) => s.reader && s.inMode && !s.detached && readerKind(s.kind) === reader);
}
