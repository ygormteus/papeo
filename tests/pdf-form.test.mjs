// Campos de formulário do editor de PDF (`src/lib/pdf/form.ts`, spec 37
// R14, R15): ordem do Tab, clique em caixa e opção, corpo do texto e o valor
// gravado. `pnpm test`.
const { controls, clicked, fontPx, cleanText, textValue, choiceValue } = await import("../src/lib/pdf/form.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);

const field = (over) => ({
  name: "f",
  kind: "text",
  readOnly: false,
  required: false,
  multiline: false,
  password: false,
  comb: false,
  editable: false,
  multiSelect: false,
  noToggleOff: false,
  maxLen: null,
  text: "",
  values: [],
  state: null,
  options: [],
  size: 0,
  color: null,
  align: 0,
  widgets: [],
  ...over,
});
const widget = (index, on = null, rect = [0, 0, 100, 20]) => ({ index, rect, on, rotation: 0 });

// Ordem do Tab: a da lista do PDF, intercalando widgets de campos diferentes.
const a = field({ name: "a", widgets: [widget(0), widget(3)] });
const b = field({ name: "b", widgets: [widget(1)] });
const order = controls([a, b]).map((c) => `${c.field.name}${c.widget.index}`);
check(order.join() === "a0,b1,a3", `ordem do Tab: ${order}`);

// Caixa: liga e desliga.
const box = field({ kind: "check", widgets: [widget(0, "Sim")] });
check(clicked(box, box.widgets[0]) === "Sim", "caixa desligada liga");
check(clicked({ ...box, state: "Sim" }, box.widgets[0]) === null, "caixa ligada desliga");
check(clicked(box, widget(1, null)) === undefined, "widget sem estado não muda");
// Opção: liga a outra; a que não desliga fica.
const radio = field({ kind: "radio", state: "azul", widgets: [widget(0, "azul"), widget(1, "verde")] });
check(clicked(radio, radio.widgets[1]) === "verde", "opção troca");
check(clicked(radio, radio.widgets[0]) === null, "opção comum desliga");
check(clicked({ ...radio, noToggleOff: true }, radio.widgets[0]) === undefined, "opção que não desliga");

// Corpo: o do campo, ou ajustado à altura com teto de 12 pt.
check(fontPx(field({ size: 10 }), widget(0), 2) === 20, "corpo do campo × zoom");
check(fontPx(field({}), widget(0, null, [0, 0, 100, 40]), 1) === 12, "teto de 12 pt");
check(Math.abs(fontPx(field({}), widget(0, null, [0, 0, 100, 10]), 1) - 8 / 1.15) < 1e-9, "ajuste à altura");
check(fontPx(field({ multiline: true }), widget(0, null, [0, 0, 100, 100]), 1) === 12, "várias linhas");

// Texto: quebra vira espaço numa linha só; tamanho máximo.
check(cleanText(field({}), "a\r\nb") === "a b", "uma linha");
check(cleanText(field({ multiline: true }), "a\r\nb") === "a\nb", "várias linhas mantêm a quebra");
check(cleanText(field({ maxLen: 3 }), "abcdef") === "abc", "tamanho máximo");
check(cleanText(field({ maxLen: 2 }), "😀😀😀") === "😀😀", "tamanho conta caracteres");

// Valor: nada quando não mudou; suspensa grava escolha.
check(textValue(field({ text: "x" }), "x") === null, "texto igual não grava");
const tv = textValue(field({ text: "x" }), "y");
check(tv?.type === "text" && tv.text === "y", "texto novo");
const cv = textValue(field({ kind: "combo", text: "SP" }), "RJ");
check(cv?.type === "choice" && cv.values[0] === "RJ", "suspensa grava escolha");
const empty = textValue(field({ kind: "combo", text: "SP" }), "");
check(empty?.type === "choice" && empty.values.length === 0, "suspensa vazia limpa");
check(choiceValue(field({ values: ["a"] }), ["a"]) === null, "lista igual não grava");
check(choiceValue(field({ values: ["a"] }), ["a", "b"])?.values.length === 2, "lista nova");

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("pdf-form ok");
