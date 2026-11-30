// Assinatura visual do editor de PDF (`src/lib/pdf/sign.ts`, spec 37 R17):
// traço normalizado de 0 a 1 em proporção fixa, carimbo dentro da página
// com a proporção da assinatura, nome digitado limpo. `pnpm test`.
const { INK_ASPECT, MIN_STAMP, normalizeInk, placeStamp, dragStamp, inkPolylines, cleanTyped, pngBase64 } = await import(
  "../src/lib/pdf/sign.ts"
);

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const near = (a, b, eps = 1e-6) => Math.abs(a - b) <= eps;
const page = { w: 600, h: 800 };

// Traço: todos os pontos de 0 a 1, centrado, proporção 3:1 preservada.
{
  const ink = normalizeInk([
    [
      { x: 100, y: 50 },
      { x: 400, y: 150 },
    ],
  ]);
  const all = ink.flat();
  check(all.every((p) => p.x >= 0 && p.x <= 1 && p.y >= 0 && p.y <= 1), "traço fora de 0..1");
  // Largura 300, altura 100 = 3:1: ocupa a mesma fração (sem a margem) nos dois eixos.
  const fx = all[1].x - all[0].x;
  const fy = all[1].y - all[0].y;
  check(near(fx, fy), `proporção do traço: ${fx} × ${fy}`);
  check(near((all[0].x + all[1].x) / 2, 0.5) && near((all[0].y + all[1].y) / 2, 0.5), "traço não centrado");
  // Traço alto e estreito: cresce na largura, mantém a forma.
  const tall = normalizeInk([[{ x: 10, y: 0 }, { x: 10, y: 90 }]]).flat();
  check(near(tall[0].x, 0.5) && tall[1].y - tall[0].y > 0.8, "traço vertical");
  check(normalizeInk([]) === null && normalizeInk([[]]) === null, "vazio deveria ser null");
  // Um ponto só vira um traço válido.
  const dot = normalizeInk([[{ x: 5, y: 5 }]]);
  check(dot.length === 1 && dot[0].length === 1, "ponto único");
  // Traços vazios no meio saem.
  check(normalizeInk([[{ x: 0, y: 0 }], [], [{ x: 9, y: 3 }]]).length === 2, "traço vazio");
}

// Carimbo pelo clique: centrado no ponto, dentro da página, com a proporção.
{
  const r = placeStamp({ x: 300, y: 400 }, INK_ASPECT, page);
  check(near(r.w / r.h, INK_ASPECT) && near(r.x + r.w / 2, 300) && near(r.y + r.h / 2, 400), "carimbo no clique");
  const edge = placeStamp({ x: 590, y: 5 }, 2, page);
  check(edge.x + edge.w <= page.w + 1e-9 && edge.y >= 0, "carimbo fora da página");
  // Página menor que o carimbo: encolhe mantendo a proporção.
  const small = placeStamp({ x: 10, y: 10 }, 0.5, { w: 300, h: 100 });
  check(small.h <= 100 + 1e-9 && near(small.w / small.h, 0.5), "carimbo alto em página baixa");
}

// Carimbo pelo arrasto: largura do arrasto, altura pela proporção.
{
  const r = dragStamp({ x: 100, y: 100 }, { x: 250, y: 300 }, 3, page);
  check(near(r.w, 150) && near(r.h, 50) && near(r.x, 100) && near(r.y, 100), `arrasto para baixo: ${JSON.stringify(r)}`);
  const up = dragStamp({ x: 250, y: 300 }, { x: 100, y: 100 }, 3, page);
  check(near(up.x, 100) && near(up.y + up.h, 300), `arrasto para cima: ${JSON.stringify(up)}`);
  check(dragStamp({ x: 100, y: 100 }, { x: 100 + MIN_STAMP - 1, y: 100 }, 3, page) === null, "arrasto pequeno");
  // Perto da borda de baixo: a altura cabe e a proporção continua.
  const low = dragStamp({ x: 0, y: 780 }, { x: 300, y: 790 }, 3, page);
  check(low.y + low.h <= page.h + 1e-9 && near(low.w / low.h, 3), `arrasto na borda: ${JSON.stringify(low)}`);
  const right = dragStamp({ x: 500, y: 10 }, { x: 900, y: 20 }, 3, page);
  check(right.x + right.w <= page.w + 1e-9, "arrasto além da direita");
}

// Prévia do traço guardado.
{
  const lines = inkPolylines({ type: "ink", width: 2, strokes: [[{ x: 0, y: 0 }, { x: 1, y: 0.5 }]] }, 150, 50);
  check(lines.length === 1 && lines[0] === "0.00,0.00 150.00,25.00", `polyline: ${lines[0]}`);
}

// Nome digitado: uma linha, sem espaços nas pontas, até 200 caracteres.
check(cleanTyped("  Ana\nSouza\t ") === "Ana Souza", "nome digitado");
check([...cleanTyped("😀".repeat(300))].length === 200, "teto do nome");
check(pngBase64("data:image/png;base64,iVBORw0KGgo=") === "iVBORw0KGgo=", "base64 do PNG");
check(pngBase64("data:image/jpeg;base64,AAAA") === null, "só PNG");

if (failures.length) {
  console.error("Falhas:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("pdf-sign ok");
