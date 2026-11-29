// Formatos de número e cores da barra de ferramentas (spec 35, R4).
import { tk } from "../i18n.svelte";

export type NumKind = "general" | "number" | "currency" | "percent" | "date" | "time" | "custom";

/** Código do formato na forma do arquivo (o backend traduz a exibição). */
export function numFormats(lang: "pt" | "en"): Record<Exclude<NumKind, "custom">, string> {
  return {
    general: "General",
    number: "#,##0.00",
    currency: lang === "pt" ? '"R$" #,##0.00' : "$#,##0.00",
    percent: "0.00%",
    date: lang === "pt" ? "dd/mm/yyyy" : "m/d/yyyy",
    time: "hh:mm:ss",
  };
}

/** Rótulos (traduzidos com `t()` na tela). */
export const NUM_KINDS: { kind: Exclude<NumKind, "custom">; label: string }[] = [
  { kind: "general", label: tk("Geral") },
  { kind: "number", label: tk("Número") },
  { kind: "currency", label: tk("Moeda") },
  { kind: "percent", label: tk("Porcentagem") },
  { kind: "date", label: tk("Data") },
  { kind: "time", label: tk("Hora") },
];

export function kindOf(fmt: string | undefined): NumKind {
  if (!fmt || fmt === "General") return "general";
  const bare = fmt.replace(/"[^"]*"/g, "").replace(/\[[^\]]*\]/g, "");
  if (bare.includes("%")) return "percent";
  if (/[dy]/i.test(bare)) return "date";
  if (/[hs]/i.test(bare)) return "time";
  if (/[$€£]/.test(fmt)) return "currency";
  if (/[0#?]/.test(bare)) return "number";
  return "custom";
}

/** Paleta de 10 colunas (cinzas, cores vivas e tons claros/escuros). */
export const SWATCHES: string[] = [
  "#000000", "#434343", "#666666", "#999999", "#b7b7b7", "#cccccc", "#d9d9d9", "#efefef", "#f3f3f3", "#ffffff",
  "#980000", "#ff0000", "#ff9900", "#ffff00", "#00ff00", "#00ffff", "#4a86e8", "#0000ff", "#9900ff", "#ff00ff",
  "#e6b8af", "#f4cccc", "#fce5cd", "#fff2cc", "#d9ead3", "#d0e0e3", "#c9daf8", "#cfe2f3", "#d9d2e9", "#ead1dc",
  "#cc4125", "#e06666", "#f6b26b", "#ffd966", "#93c47d", "#76a5af", "#6d9eeb", "#6fa8dc", "#8e7cc3", "#c27ba0",
  "#5b0f00", "#660000", "#783f04", "#7f6000", "#274e13", "#0c343d", "#1c4587", "#073763", "#20124d", "#4c1130",
];
