import catalog from "./social.json" with { type: "json" };
import type { ServiceView } from "./api";

export const networks = catalog;
export type Network = (typeof networks)[number];
export const discord = {
  name: "Discord",
  url: "https://discord.com/channels/@me",
  mark: "DC",
  color: "#5965d8",
};

/** Não inferir um serviço pelo nome, por domínio aproximado ou por prefixo. */
export function destination(s: Pick<ServiceView, "kind" | "url">): Network | undefined {
  if (s.kind === "discord" && [discord.url, "https://discord.com/app"].includes(s.url)) return discord;
  return s.kind === "custom" ? networks.find((n) => n.url === s.url) : undefined;
}

/** Links copiados de um canal ou DM. Nunca transportar busca, convite ou token. */
export const isChannel = (url: string) =>
  /^https:\/\/discord\.com\/channels\/(?:@me|[1-9][0-9]{0,19})\/[1-9][0-9]{0,19}$/.test(url);
