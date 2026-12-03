// Backend de PDF simulado para `pnpm dev` no navegador (`#pdf`): ~300 páginas
// A4, algumas em paisagem. No navegador não há protocolo `papeo-pdf`; a
// imagem de cada página é um SVG em data URL (número grande, moldura e as
// mesmas palavras que `pdf_text` devolve, cada uma com `textLength` para o
// retângulo casar com o desenho). Texto, busca, sumário e links são falsos
// mas seguem o contrato de `pdf_text`/`pdf_find`/`pdf_outline`/`pdf_links`.
// Com `?senha` na URL (`/?senha#pdf`), o documento pede senha (spec 46):
// abertura `1234`, dono `dono`; aberto como usuário, só imprimir é liberado.

import type {
  PdfAnnotKind,
  PdfEdit,
  PdfFind,
  PdfFormField,
  PdfLink,
  PdfMark,
  PdfMeta,
  PdfOp,
  PdfOutlineItem,
  PdfPageAnnotation,
  PdfPermissions,
  PdfProtect,
  PdfProtection,
  PdfRect,
  PdfSaved,
  PdfSignature,
  PdfText,
  PdfTextRun,
} from "../api";
import { kindBounds, toHex } from "./annot";

const SUBTYPE: Record<string, string> = {
  highlight: "Highlight",
  underline: "Underline",
  strikeOut: "StrikeOut",
  squiggly: "Squiggly",
  note: "Text",
  textBox: "FreeText",
  ink: "Ink",
  rectangle: "Square",
  ellipse: "Circle",
  line: "Line",
};
const subtypeOf = (k: PdfAnnotKind) => SUBTYPE[k.type === "markup" || k.type === "shape" ? k.kind : k.type];

interface MWord {
  t: string;
  x0: number;
  x1: number;
  size: number;
  base: number;
  rtl: boolean;
  link: boolean;
}
interface MPage {
  lines: MWord[][];
  rtl: boolean[];
  text: PdfText;
  links: PdfLink[];
}

const POOL = [
  "documento", "leitor", "página", "relatório", "ação", "orçamento", "contrato", "conclusão", "resumo", "análise",
  "Papeo", "janela", "arquivo", "texto", "busca", "miniatura", "sumário", "capítulo", "seção", "índice",
  "Lorem", "ipsum", "dolor", "amet", "número", "pesquisa", "São", "Paulo", "café", "coração",
];
const ARABIC = ["مرحبا", "بالعالم", "هذا", "نص", "عربي"];
const PAGE_COUNT = 300;
const BATCH = 25;
const MAX_QUERY = 200;

function rng(seed: number) {
  let a = (seed + 1) * 2654435761;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const norm = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");

function buildPage(i: number, w: number, h: number): MPage {
  const rand = rng(i);
  const lines: MWord[][] = [];
  const rtl: boolean[] = [];
  const word = (t: string, x0: number, width: number, size: number, base: number, isRtl = false, link = false): MWord => ({
    t, x0, x1: x0 + width, size, base, rtl: isRtl, link,
  });
  lines.push([word("top-left", 40, 80, 20, 60)]);
  rtl.push(false);
  const digits = String(i + 1);
  const bw = digits.length * 0.55 * 160;
  lines.push([word(digits, w / 2 - bw / 2, bw, 160, h / 2)]);
  rtl.push(false);

  const size = 12;
  const count = Math.min(14, Math.floor((h - 60 - (h / 2 + 40)) / 18));
  for (let n = 0; n < count; n++) {
    const base = h / 2 + 40 + n * 18;
    if (n === 1 && i % 50 === 2) {
      let x = w - 40;
      const ws: MWord[] = [];
      for (const t of ARABIC) {
        const width = t.length * size * 0.5;
        ws.push(word(t, x - width, width, size, base, true));
        x -= width + size * 0.3;
      }
      lines.push(ws);
      rtl.push(true);
      continue;
    }
    const ws: MWord[] = [];
    let x = 40;
    for (let k = 0; ; k++) {
      let t = k === 0 && n === 0 ? "Papeo" : POOL[Math.floor(rand() * POOL.length)];
      if (n === 3 && k === 2 && i % 4 === 0) t = "relatório";
      const width = t.length * size * 0.52;
      if (x + width > w - 40) break;
      ws.push(word(t, x, width, size, base));
      x += width + size * 0.3;
    }
    lines.push(ws);
    rtl.push(false);
  }

  // Links: o 1º e o 2º vocábulo de uma linha viram link (interno, http ou mailto).
  const links: PdfLink[] = [];
  const kind = i % 7;
  if (kind === 1 || kind === 3 || kind === 5) {
    const ln = lines[2 + kind];
    const first = ln?.[0];
    const last = ln?.[Math.min(1, (ln?.length ?? 1) - 1)];
    if (ln && first && last) {
      first.link = true;
      last.link = true;
      const r: PdfRect = [first.x0, first.base - first.size * 0.85, last.x1, first.base + first.size * 0.25];
      if (kind === 1) links.push({ r, page: (i + 10) % PAGE_COUNT });
      else if (kind === 3) links.push({ r, uri: "https://example.com/papeo" });
      else links.push({ r, uri: "mailto:ola@example.com" });
    }
  }

  const text: PdfText = { words: [], lines: [] };
  for (let l = 0; l < lines.length; l++) {
    const from = text.words.length;
    for (const x of lines[l]) {
      text.words.push({ t: x.t, r: [x.x0, x.base - x.size * 0.85, x.x1, x.base + x.size * 0.25] });
    }
    text.lines.push({ from, to: text.words.length, rtl: rtl[l] });
  }
  return { lines, rtl, text, links };
}

/** Linhas de um grupo de palavras que contém `query` (já normalizada). */
function findInPage(p: MPage, page: number, q: string): { page: number; rects: PdfRect[] }[] {
  const hits: { page: number; rects: PdfRect[] }[] = [];
  for (const ln of p.text.lines) {
    const ws = p.text.words.slice(ln.from, ln.to);
    let joined = "";
    const spans: { s: number; e: number }[] = [];
    ws.forEach((w, k) => {
      if (k) joined += " ";
      const s = joined.length;
      joined += norm(w.t);
      spans.push({ s, e: joined.length });
    });
    for (let at = joined.indexOf(q); at >= 0; at = joined.indexOf(q, at + q.length)) {
      const end = at + q.length;
      const a = spans.findIndex((sp) => sp.e > at);
      let b = a;
      while (b + 1 < ws.length && spans[b + 1].s < end) b++;
      if (a < 0) continue;
      const ra = ws[a].r;
      const rb = ws[b].r;
      let x0 = ra[0];
      let x1 = rb[2];
      if (!ln.rtl) {
        const la = Math.max(1, spans[a].e - spans[a].s);
        const lb = Math.max(1, spans[b].e - spans[b].s);
        x0 = ra[0] + ((ra[2] - ra[0]) * Math.max(0, at - spans[a].s)) / la;
        x1 = rb[0] + ((rb[2] - rb[0]) * Math.min(lb, end - spans[b].s)) / lb;
      } else {
        x0 = Math.min(ra[0], rb[0]);
        x1 = Math.max(ra[2], rb[2]);
      }
      hits.push({ page, rects: [[x0, Math.min(ra[1], rb[1]), x1, Math.max(ra[3], rb[3])]] });
    }
  }
  return hits;
}

function outline(): PdfOutlineItem[] {
  return Array.from({ length: 10 }, (_, c) => ({
    title: `Capítulo ${c + 1}`,
    page: c === 8 ? null : c * 30,
    children: Array.from({ length: 3 }, (_, s) => ({
      title: `${c + 1}.${s + 1} Seção de exemplo`,
      page: c * 30 + s * 8 + 2,
      children: [],
    })),
  }));
}

export function createPdfMock() {
  // PDF protegido por senha (spec 46).
  const params = typeof location !== "undefined" ? new URLSearchParams(location.search) : new URLSearchParams();
  const withPassword = params.has("senha");
  // `?senha=rc4`: RC4 de 128 bits (oferece atualizar para AES-256 como
  // dono); `?senha=mesma`: RC4 com dono igual à de abertura (não atualiza).
  const variant = params.get("senha") ?? "";
  // `?juntado`: resultado de "Juntar PDFs…" com fonte protegida (R20).
  const protectedSources = params.has("juntado");
  let locked = withPassword;
  let protection: PdfProtection | null = null;
  const printOnly: PdfPermissions = {
    print: true,
    printHigh: true,
    copy: false,
    annotate: false,
    fill: false,
    modify: false,
    assemble: false,
  };
  const allowed = (bit: keyof PdfPermissions) => !protection || protection.owner || protection.permissions[bit];
  const pages = Array.from({ length: PAGE_COUNT }, (_, i) => (i % 17 === 5 ? { w: 842, h: 595 } : { w: 595, h: 842 }));
  const cache = new Map<number, MPage>();
  const ops: PdfOp[] = [];
  let cursor = 0;
  let saved: number | null = 0;
  let rev = 0;
  // Anotações da página como as operações aplicadas as deixam (a página 0
  // já traz um carimbo, que só pode ser excluído).
  const annotsOf = (page: number): PdfPageAnnotation[] => {
    const list: PdfPageAnnotation[] =
      page === 0
        ? [{ index: 0, subtype: "Stamp", rect: [380, 60, 540, 110], color: { r: 0.8, g: 0, b: 0 }, text: "", author: "Bia", kind: null }]
        : [];
    for (const op of ops.slice(0, cursor)) {
      if (!("page" in op) || op.page !== page) continue;
      if (op.op === "addAnnotation" || op.op === "replaceAnnotation") {
        const k = op.annotation.kind;
        const a: PdfPageAnnotation = {
          index: 0,
          subtype: subtypeOf(k),
          rect: kindBounds(k),
          color: op.annotation.color,
          text: k.type === "note" || k.type === "textBox" ? k.text : "",
          author: op.annotation.author ?? "",
          kind: k,
        };
        if (op.op === "addAnnotation") list.push(a);
        else if (list[op.index]) list[op.index] = a;
      } else if (op.op === "deleteAnnotation") list.splice(op.index, 1);
    }
    return list.map((a, i) => ({ ...a, index: i }));
  };
  let author: string | null = null;
  let signatures: PdfSignature[] = [];
  // Formulário na página 0 (spec 37 R14): um campo de cada tipo, com os
  // valores que as operações `setField` aplicadas deixam.
  const fieldsOf = (page: number): PdfFormField[] => {
    if (page !== 0) return [];
    const base = {
      readOnly: false, required: false, multiline: false, password: false, comb: false, editable: false,
      multiSelect: false, noToggleOff: false, maxLen: null, text: "", values: [], state: null, options: [],
      size: 0, color: null, align: 0,
    } satisfies Omit<PdfFormField, "name" | "kind" | "widgets">;
    const w = (index: number, rect: PdfRect, on: string | null = null) => ({ index, rect, on, rotation: 0 });
    const list: PdfFormField[] = [
      { ...base, name: "nome", kind: "text", maxLen: 40, widgets: [w(100, [60, 560, 300, 582])] },
      { ...base, name: "obs", kind: "text", multiline: true, widgets: [w(101, [60, 592, 300, 650])] },
      { ...base, name: "aceito", kind: "check", widgets: [w(102, [60, 662, 76, 678], "Sim")] },
      {
        ...base, name: "cor", kind: "radio", noToggleOff: true, state: "azul",
        widgets: [w(103, [120, 662, 136, 678], "azul"), w(104, [150, 662, 166, 678], "verde")],
      },
      {
        ...base, name: "uf", kind: "combo", text: "SP",
        options: [{ value: "SP", label: "São Paulo" }, { value: "RJ", label: "Rio de Janeiro" }],
        widgets: [w(105, [60, 690, 200, 710])],
      },
      {
        ...base, name: "frutas", kind: "list", multiSelect: true,
        options: ["maçã", "pera", "uva", "manga"].map((v) => ({ value: v, label: v })),
        widgets: [w(106, [220, 690, 340, 760])],
      },
      { ...base, name: "protocolo", kind: "text", readOnly: true, text: "2026-0042", widgets: [w(107, [360, 560, 520, 582])] },
    ];
    for (const op of ops.slice(0, cursor)) {
      if (op.op !== "setField") continue;
      const f = list.find((x) => x.name === op.name);
      if (!f) continue;
      const v = op.value;
      if (v.type === "text") f.text = v.text;
      else if (v.type === "state") f.state = v.state;
      else if (f.kind === "combo") f.text = v.values[0] ?? "";
      else f.values = v.values;
    }
    return list;
  };
  // Arrumação das páginas pela lista (R24): página de origem (-1 em branco
  // ou de outro PDF), quartos de volta e o tamanho na tela.
  type Slot = { base: number; q: number; w: number; h: number };
  const arranged = (): Slot[] => {
    let cur: Slot[] = pages.map((p, i) => ({ base: i, q: 0, w: p.w, h: p.h }));
    const turn = (c: Slot, q: number): Slot => (q % 2 ? { ...c, q: (c.q + q) % 4, w: c.h, h: c.w } : { ...c, q: (c.q + q) % 4 });
    for (const op of ops.slice(0, cursor)) {
      if (op.op === "rotatePages") cur = cur.map((c, i) => (op.pages.includes(i) ? turn(c, op.quarters) : c));
      else if (op.op === "deletePages") cur = cur.filter((_, i) => !op.pages.includes(i));
      else if (op.op === "movePages") {
        const m = op.pages.map((i) => cur[i]);
        cur = cur.filter((_, i) => !op.pages.includes(i));
        cur.splice(op.to, 0, ...m);
      } else if (op.op === "duplicatePages") cur = cur.flatMap((c, i) => (op.pages.includes(i) ? [c, { ...c }] : [c]));
      else if (op.op === "insertBlank") cur.splice(op.at, 0, { base: -1, q: 0, w: op.width, h: op.height });
      else if (op.op === "insertPages") cur.splice(op.at, 0, ...[0, 1].map(() => ({ base: -1, q: 0, w: 595, h: 842 })));
    }
    return cur;
  };
  const shownPages = () => arranged().map(({ w, h }) => ({ w, h }));
  const editState = (): PdfEdit => ({
    rev,
    pages: shownPages(),
    canUndo: cursor > 0,
    canRedo: cursor < ops.length,
    modified: saved !== cursor,
  });
  const EMPTY: MPage = { lines: [], rtl: [], text: { words: [], lines: [] }, links: [] };
  /** Página na posição `i` da arrumação atual. */
  const page = (i: unknown): MPage => {
    const slots = arranged();
    if (typeof i !== "number" || !Number.isInteger(i) || i < 0 || i >= slots.length) throw "pageOutOfRange";
    const b = slots[i].base;
    if (b < 0) return EMPTY;
    let p = cache.get(b);
    if (!p) {
      p = buildPage(b, pages[b].w, pages[b].h);
      cache.set(b, p);
    }
    return p;
  };

  (window as { __PAPEO_PDF_MOCK?: unknown }).__PAPEO_PDF_MOCK = (i: number, w: number, h: number) => {
    const p = page(i);
    const words = p.lines
      .flat()
      .map((x) => {
        const fill = x.link ? "#2563eb" : x.size > 100 ? "#52525b" : "#3f3f46";
        return (
          `<text x="${x.x0}" y="${x.base}" font-size="${x.size}" font-family="sans-serif" fill="${fill}"` +
          `${x.link ? ' text-decoration="underline"' : ""}${x.rtl ? ' direction="rtl"' : ""}` +
          ` textLength="${x.x1 - x.x0}" lengthAdjust="spacingAndGlyphs">${esc(x.t)}</text>`
        );
      })
      .join("");
    const svg =
      `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">` +
      `<rect width="${w}" height="${h}" fill="#fff"/>` +
      `<rect x="20" y="20" width="${w - 40}" height="${h - 40}" fill="none" stroke="#3b82f6" stroke-width="3"/>` +
      words +
      annotsOf(i)
        .map((a) => {
          const r = a.rect;
          const c = a.color ? toHex(a.color) : "#888";
          const fill = a.subtype === "Highlight" ? `fill="${c}" fill-opacity="0.35"` : `fill="none"`;
          return `<rect x="${r[0]}" y="${r[1]}" width="${r[2] - r[0]}" height="${r[3] - r[1]}" ${fill} stroke="${c}" stroke-width="2"/>`;
        })
        .join("") +
      `</svg>`;
    return "data:image/svg+xml;utf8," + encodeURIComponent(svg);
  };

  return (cmd: string, args: Record<string, unknown> = {}): unknown => {
    switch (cmd) {
      case "pdf_meta": {
        const m: PdfMeta = {
          title: "Documento de teste.pdf",
          path: null,
          pages: locked ? [] : shownPages(),
          lang: "pt",
          position: null,
          signed: false,
          form: true,
          attachment: false,
          edit: editState(),
          locked,
          protection,
          protectedSources,
        };
        return m;
      }
      // Senha (spec 46): a derivação demora de propósito.
      case "pdf_unlock": {
        if (!locked) throw "notLocked";
        const password = String(args.password ?? "");
        return new Promise((done, fail) =>
          setTimeout(() => {
            if (password !== "1234" && password !== "dono") return fail("wrongPassword");
            locked = false;
            const rc4 = variant === "rc4" || variant === "mesma";
            protection = {
              algorithm: rc4 ? "rc4-128" : "aes-256",
              revision: rc4 ? 3 : 6,
              permissions: printOnly,
              owner: password === "dono",
              userPassword: true,
              ...(variant === "mesma" ? { upgradeBlocked: "samePassword" as const } : {}),
            };
            done(undefined);
          }, 400),
        );
      }
      case "pdf_unlock_owner": {
        const password = String(args.password ?? "");
        return new Promise((done, fail) =>
          setTimeout(() => {
            if (password === "1234") return fail("notOwner");
            if (password !== "dono" || !protection) return fail("wrongPassword");
            protection = { ...protection, owner: true };
            done(undefined);
          }, 400),
        );
      }
      case "pdf_close":
        return undefined;
      // Edição (spec 37): guarda só a lista; as imagens não mudam no mock.
      case "pdf_edit": {
        const op = args.op as PdfOp;
        const need: Record<string, keyof PdfPermissions> = {
          addAnnotation: "annotate",
          replaceAnnotation: "annotate",
          deleteAnnotation: "annotate",
          setField: "fill",
          addText: "modify",
          cover: "modify",
          stamp: "modify",
          replaceText: "modify",
        };
        const bit = need[op.op] ?? "assemble";
        if (!allowed(bit)) throw "perm" + bit[0].toUpperCase() + bit.slice(1);
        if (op.op === "setField") {
          const f = fieldsOf(0).find((x) => x.name === op.name);
          if (!f) throw "fieldNotFound";
          if (f.readOnly) throw "fieldReadOnly";
        }
        ops.splice(cursor);
        ops.push(op);
        cursor = ops.length;
        if (saved !== null && saved > cursor) saved = null;
        rev++;
        return editState();
      }
      case "pdf_undo":
        if (cursor > 0) { cursor--; rev++; }
        return editState();
      case "pdf_redo":
        if (cursor < ops.length) { cursor++; rev++; }
        return editState();
      case "pdf_save":
      case "pdf_save_as":
        if (args.protect && protection && !protection.owner && (args.protect as { mode: string }).mode !== "keep") throw "ownerRequired";
        if (args.protect) console.info("[mock] proteção da cópia", (args.protect as { mode: string }).mode);
        // Cópia achatada: a janela continua no documento dela.
        if (args.flatten) return { path: "/Users/voce/Documentos/Achatado.pdf", title: "Documento de teste.pdf", edit: editState() } satisfies PdfSaved;
        saved = cursor;
        // A proteção escolhida passa a ser a do documento (spec 46 R19).
        if (cmd === "pdf_save_as" && args.protect) {
          const p = args.protect as PdfProtect;
          if (p.mode === "none") protection = null;
          else if (p.mode === "upgrade" && protection) protection = { ...protection, algorithm: "aes-256", revision: 6 };
          else if (p.mode === "new")
            protection = { algorithm: "aes-256", revision: 6, permissions: p.permissions, owner: true, userPassword: !!p.user };
        }
        return { path: "/Users/voce/Documentos/Documento de teste.pdf", title: "Documento de teste.pdf", edit: editState() } satisfies PdfSaved;
      case "pdf_cancel_close":
        return undefined;
      case "pdf_annots":
        page(args.page);
        return annotsOf(args.page as number);
      case "pdf_fields":
        page(args.page);
        return fieldsOf(args.page as number);
      case "pdf_author":
        return author;
      // Troca de texto (R21, R22): um trecho que troca e um que só cobre.
      case "pdf_text_runs": {
        page(args.page);
        if (args.page !== 0) return [];
        const replaced = ops.slice(0, cursor).filter((o) => o.op === "replaceText" && o.run === 3);
        const last = replaced[replaced.length - 1];
        const white = { r: 1, g: 1, b: 1 };
        return [
          {
            index: 3,
            text: last && last.op === "replaceText" ? last.text : "Contrato de serviços",
            rect: [72, 60, 250, 76],
            at: { x: 72, y: 61.5 },
            size: 14,
            color: { r: 0, g: 0, b: 0 },
            upright: true,
            chars: "Contrato deseviçsçãp",
            refusal: null,
            background: white,
          },
          {
            index: 9,
            text: "Fonte padrão",
            rect: [72, 100, 170, 112],
            at: { x: 72, y: 101.4 },
            size: 11,
            color: { r: 0.2, g: 0.2, b: 0.2 },
            upright: true,
            chars: "",
            refusal: "fontNotEmbedded",
            background: white,
          },
        ] satisfies PdfTextRun[];
      }
      // Páginas (R25, R26): o mock insere duas páginas em branco e só
      // anuncia o que gravaria.
      case "pdf_insert_from": {
        const at = Number(args.at);
        // Com `?senha`, a fonte também pede senha (`fonte`).
        if (withPassword && args.password == null) throw "sourceEncrypted";
        if (withPassword && args.password !== "fonte") throw "sourceWrongPassword";
        if (!Number.isInteger(at) || at < 0 || at > arranged().length) throw "pageOutOfRange";
        ops.splice(cursor);
        ops.push({ op: "insertPages", at, source: 0 });
        cursor = ops.length;
        if (saved !== null && saved > cursor) saved = null;
        rev++;
        return editState();
      }
      case "pdf_extract":
        console.info("[mock] pdf_extract", args.pages);
        return "/Users/voce/Documentos/Documento de teste (páginas).pdf";
      case "pdf_merge":
        console.info("[mock] pdf_merge (diálogo)");
        return undefined;
      case "pdf_signatures":
        return signatures;
      case "pdf_signature_save":
        if (signatures.length >= 5) throw "full";
        signatures = [{ id: Math.random().toString(16).slice(2, 18).padEnd(16, "0"), mark: args.mark as PdfMark }, ...signatures];
        return signatures;
      case "pdf_signature_delete":
        signatures = args.id == null ? [] : signatures.filter((s) => s.id !== args.id);
        return signatures;
      case "pdf_set_author":
        author = String(args.name ?? "").trim().slice(0, 100);
        return author;
      // Tela Documentos no navegador: não há janela do leitor para abrir.
      case "pdf_open":
        console.info("[mock] pdf_open", args.path ?? "(diálogo)");
        return undefined;
      case "pdf_text":
        return page(args.page).text;
      case "pdf_links":
        return page(args.page).links;
      case "pdf_outline":
        return outline();
      case "pdf_find": {
        const query = String(args.query ?? "");
        const from = typeof args.from === "number" ? Math.max(0, Math.floor(args.from)) : 0;
        if ([...query].length > MAX_QUERY) throw "queryTooLong";
        const q = norm(query.trim());
        if (!q) return { hits: [], next: null } satisfies PdfFind;
        const hits: PdfFind["hits"] = [];
        const end = Math.min(PAGE_COUNT, from + BATCH);
        for (let i = from; i < end; i++) hits.push(...findInPage(page(i), i, q));
        return { hits, next: end >= PAGE_COUNT ? null : end } satisfies PdfFind;
      }
      case "pdf_position":
        return undefined;
      case "pdf_print":
        if (!allowed("print")) throw "permPrint";
        window.print();
        return undefined;
      case "pdf_save_copy":
        return "/Users/voce/Documentos/Documento de teste.pdf";
      case "pdf_open_link": {
        const l = page(args.page).links[Number(args.index)];
        if (!l || !l.uri) throw "badLink";
        console.info("[mock] pdf_open_link", args.page, args.index, l.uri);
        return undefined;
      }
    }
    throw new Error(`mock: comando ${cmd} não existe`);
  };
}
