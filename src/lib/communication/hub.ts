import type { ServiceView } from "../api";
import type { Item, Of, Origin, Phase } from "./records";
import type { MailHit } from "./mail";

export type Boards = Record<string, Item[]>;
export type Change = (s: ServiceView, row: Item, remove?: boolean) => Promise<boolean>;
export type StartFollow = {
  service: ServiceView;
  origin: Origin;
  title: string;
  person?: string;
  initial?: Phase;
  existing?: Of<"follow">;
};
export type FollowRequest = (options: StartFollow) => void;
export type Open = (s: ServiceView, o: Origin, title: string) => void;
export type OpenMail = (hit: MailHit) => void;
export const accountLabel = (s: ServiceView) =>
  [s.name, s.mail?.user ?? s.talk?.user].filter(Boolean).join(" · ");
