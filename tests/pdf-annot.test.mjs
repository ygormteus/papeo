// Cálculos das anotações do editor de PDF (`src/lib/pdf/annot.ts`, spec 37
// R9–R11): limites, mover sem sair da página, redimensionar, cores,
// retângulos da seleção de texto e a volta da tela para a página. `pnpm test`.
const {
  kindBounds,
  translate,
  resize,
  resizable,
  coreBounds,
  toHex,
  fromHex,
  mergeLineRects,
  unboxPoint,
  NOTE_SIZE,
} = await import("../src/lib/pdf/annot.ts");
const { boxPoint } = await import("../src/lib/pdf/layout.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const near = (a, b) => Math.abs(a - b) < 1e-6;
const nearAll = (a, b) => a.length === b.length && a.every((v, i) => near(v, b[i]));

const page = { w: 600, h: 800 };

// Limites.
check(nearAll(kindBounds({ type: "note", at: { x: 10, y: 20 }, text: "" }), [10, 20, 10 + NOTE_SIZE, 20 + NOTE_SIZE]), "nota");
check(
  nearAll(
    kindBounds({ type: "markup", kind: "highlight", rects: [{ x: 10, y: 10, w: 50, h: 10 }, { x: 5, y: 30, w: 20, h: 10 }] }),
    [5, 10, 60, 40],
  ),
  "marcação: união dos trechos",
);
check(nearAll(kindBounds({ type: "ink", strokes: [[{ x: 10, y: 10 }, { x: 20, y: 30 }]], width: 4 }), [8, 8, 22, 32]), "tinta com metade da espessura");

// Mover: não sai da página.
const box = { type: "shape", kind: "rectangle", rect: { x: 550, y: 10, w: 40, h: 20 }, width: 2, fill: null };
const moved = translate(box, 100, -50, page);
check(near(moved.rect.x, 560) && near(moved.rect.y, 0), `mover limitado à página: ${JSON.stringify(moved.rect)}`);
const line = { type: "line", from: { x: 10, y: 10 }, to: { x: 50, y: 60 }, width: 1, arrow: false };
const ml = translate(line, 5, 5, page);
check(near(ml.from.x, 15) && near(ml.to.y, 65), "mover linha");

// Redimensionar: pontos escalados para a nova caixa.
check(resizable(box) && !resizable({ type: "note", at: { x: 0, y: 0 }, text: "" }), "nota não redimensiona");
const ink = { type: "ink", strokes: [[{ x: 0, y: 0 }, { x: 10, y: 20 }]], width: 2 };
const big = resize(ink, [100, 100, 120, 140]);
check(nearAll(coreBounds(big), [100, 100, 120, 140]), `tinta redimensionada: ${JSON.stringify(coreBounds(big))}`);
const rb = resize(box, [0, 0, 10, 10]);
check(near(rb.rect.w, 10) && near(rb.rect.h, 10), "retângulo redimensionado");

// Cores.
check(toHex({ r: 1, g: 0.5, b: 0 }) === "#ff8000", "toHex");
check(toHex(fromHex("#3B82F6")) === "#3b82f6", "fromHex ida e volta");
check(fromHex("azul") === null, "cor inválida");

// Seleção: palavras da mesma linha viram um trecho; outra linha, outro.
const merged = mergeLineRects([
  [10, 100, 40, 112],
  [44, 100, 80, 112],
  [10, 120, 60, 132],
  [0, 0, 0.1, 0.1],
]);
check(merged.length === 2 && nearAll(merged[0], [10, 100, 80, 112]), `trechos: ${JSON.stringify(merged)}`);

// Tela → página é a inversa de página → tela, em todos os giros.
const p = { w: 300, h: 200 };
for (const rot of [0, 90, 180, 270]) {
  for (const zoom of [0.5, 1, 2.5]) {
    const b = boxPoint(p, zoom, rot, 37, 81);
    const back = unboxPoint(p, zoom, rot, b.x, b.y);
    check(near(back.x, 37) && near(back.y, 81), `giro ${rot} zoom ${zoom}: ${JSON.stringify(back)}`);
  }
}

if (failures.length) {
  console.error(failures.map((f) => "- " + f).join("\n"));
  process.exit(1);
}
console.log("pdf-annot ok");
