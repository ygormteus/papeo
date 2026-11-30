// Seleção e edição da célula (spec 35).
import type { Rect } from "./data";

/** `a*` é a célula ativa (onde se digita); `f*` é o outro canto do retângulo. */
export interface Sel {
  ar: number;
  ac: number;
  fr: number;
  fc: number;
}

export interface Edit {
  r: number;
  c: number;
  text: string;
  /** Texto de partida (F2/duplo clique): igual ao final, nada é gravado. */
  orig: string | null;
  source: "cell" | "bar";
  /** `enter`: começou digitando (setas gravam e andam); `edit`: F2/duplo clique. */
  mode: "enter" | "edit";
  error: string;
}

export function selRect(s: Sel): Rect {
  return {
    r1: Math.min(s.ar, s.fr),
    r2: Math.max(s.ar, s.fr),
    c1: Math.min(s.ac, s.fc),
    c2: Math.max(s.ac, s.fc),
  };
}
