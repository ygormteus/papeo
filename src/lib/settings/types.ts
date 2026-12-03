import type { Snapshot } from "../api";

export type Run = (action: Promise<Snapshot | void>) => Promise<unknown>;
