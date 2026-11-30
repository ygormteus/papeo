// Cálculos puros dos campos de formulário (spec 37 R14, R15): ordem do Tab,
// clique em caixa e opção, corpo do texto na tela e o valor a gravar.

import type { PdfFieldValue, PdfFieldWidget, PdfFormField } from "../api";

/** Um controle na página: o campo e um widget dele. */
export interface FieldControl {
  field: PdfFormField;
  widget: PdfFieldWidget;
}

/** Controles da página na ordem da lista do PDF (a ordem do Tab). */
export function controls(fields: PdfFormField[]): FieldControl[] {
  return fields
    .flatMap((field) => field.widgets.map((widget) => ({ field, widget })))
    .sort((a, b) => a.widget.index - b.widget.index);
}

/** Estado depois do clique no widget: liga o dele; clicar no que já está
 *  ligado desliga, menos na opção que não desliga. `undefined`: nada muda. */
export function clicked(field: PdfFormField, widget: PdfFieldWidget): string | null | undefined {
  if (!widget.on) return undefined;
  if (field.state !== widget.on) return widget.on;
  if (field.kind === "radio" && field.noToggleOff) return undefined;
  return null;
}

/** Corpo do texto na tela, em pixels: o do campo, ou ajustado à altura
 *  (uma linha) com o teto de 12 pt (o mesmo ajuste da aparência gravada). */
export function fontPx(field: PdfFormField, widget: PdfFieldWidget, zoom: number): number {
  if (field.size > 0) return field.size * zoom;
  const h = widget.rect[3] - widget.rect[1];
  if (field.multiline || field.kind === "list") return 12 * zoom;
  return Math.min(12, Math.max(4, (h - 2) / 1.15)) * zoom;
}

/** Texto digitado no formato do campo: sem quebra numa linha só, até o
 *  tamanho máximo. */
export function cleanText(field: PdfFormField, text: string): string {
  let t = text.replace(/\r\n?/g, "\n");
  if (!field.multiline) t = t.replace(/\n/g, " ");
  if (field.maxLen !== null) t = [...t].slice(0, field.maxLen).join("");
  return t;
}

/** O valor que o controle grava, ou `null` se nada mudou. */
export function textValue(field: PdfFormField, text: string): PdfFieldValue | null {
  const t = cleanText(field, text);
  if (field.kind === "combo") {
    if (t === field.text) return null;
    return { type: "choice", values: t ? [t] : [] };
  }
  return t === field.text ? null : { type: "text", text: t };
}

/** Valores escolhidos numa lista, ou `null` se nada mudou. */
export function choiceValue(field: PdfFormField, values: string[]): PdfFieldValue | null {
  const same = values.length === field.values.length && values.every((v, i) => v === field.values[i]);
  return same ? null : { type: "choice", values };
}
