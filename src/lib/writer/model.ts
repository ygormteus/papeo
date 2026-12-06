// Modelo do documento na janela (spec 50): o que a tela desenha e o que a
// edição muda. Vem de `writer_doc` (`fromDoc`) e volta ao backend como
// `writer_apply` (`toEdit`): bloco que não mudou vai como `keep` e sai do
// arquivo byte a byte (R11). Puro: `tests/writer-model.test.mjs`.
import type { BlockIn, BlockOut, Borders, CellIn, DocOut, InlineIn, InlineOut, ListIn, Lock, ParaFmt, RowIn, RunFmt, Src } from "./types";

/** Item travado que volta como está: chamada de nota, comentário, marcador,
 *  campo, controle de conteúdo… (R12). */
export type KeptItem = Extract<InlineOut, { t: "note" | "comment" | "mark" | "kept" }>;

/** `auto` (trecho e tabulação): sem formatação direta, herda a do estilo
 *  do parágrafo; vai sem `f` nem `from` (sem `rPr`). */
export type Item =
  | { t: "text"; text: string; f: RunFmt; link?: number; rev?: { insert: boolean; author: string }; from?: Src; auto?: boolean }
  | { t: "tab"; f: RunFmt; from?: Src; auto?: boolean }
  | { t: "br"; kind: "line" | "page" | "column" }
  | { t: "img"; src?: Src; part: string; w: number; h: number; floating?: boolean; alt: string; link?: number }
  | { t: "keep"; item: KeptItem; f?: RunFmt };

export interface List {
  /** Lista do arquivo; sem, lista nova (`key`). */
  numId?: number;
  key?: number;
  restartOf?: number;
  level: number;
  bullet: boolean;
  label: string;
  f: RunFmt;
}

export interface Para {
  t: "p";
  /** Original de onde veio (dois parágrafos com o mesmo, se foi dividido). */
  from?: number;
  style?: string;
  fmt: ParaFmt;
  mark: RunFmt;
  list?: List;
  items: Item[];
  lock?: Lock;
  section: boolean;
  /** Mudou desde a abertura (sem: sai `keep`). */
  dirty: boolean;
  /** A pessoa mudou a formatação do parágrafo: vai `fmt` (só o que difere
   *  vira formatação direta); sem, a do original (ou a do estilo). */
  fmtSet?: boolean;
}

export interface Cell {
  src?: Src;
  /** Célula nova: a original de onde copiar `w:tcPr`. */
  like?: Src;
  span: number;
  vMerge: number;
  rowSpan: number;
  width?: number;
  shading?: string;
  borders: Borders;
  vAlign: number;
  blocks: Block[];
  dirty: boolean;
}

export interface Row {
  src?: Src;
  /** Linha nova: a original de onde copiar `w:trPr`. */
  like?: Src;
  header: boolean;
  height?: [number, boolean];
  gridBefore: number;
  cells: Cell[];
  dirty: boolean;
}

export interface Table {
  t: "table";
  from?: number;
  style?: string;
  grid: number[];
  borders: Borders;
  align: number;
  indent: number;
  rows: Row[];
  lock?: Lock;
  dirty: boolean;
}

export interface Kept {
  t: "kept";
  id: number;
  kind: string;
  blocks: Block[];
}

export type Block = Para | Table | Kept;

export function fromDoc(doc: DocOut, blocks: BlockOut[] = doc.body): Block[] {
  const f = (i: number) => doc.fmts[i] ?? {};
  const item = (it: InlineOut): Item => {
    switch (it.t) {
      case "text":
        return { t: "text", text: it.text, f: f(it.f), link: it.link, rev: it.rev, from: it.src };
      case "tab":
        return { t: "tab", f: f(it.f), from: it.src };
      case "br":
        return { t: "br", kind: it.kind };
      case "img":
        return { t: "img", src: it.src, part: it.part, w: it.w, h: it.h, floating: it.floating, alt: it.alt, link: it.link };
      case "note":
      case "kept":
        return { t: "keep", item: it, f: f(it.f) };
      default:
        return { t: "keep", item: it };
    }
  };
  const block = (b: BlockOut): Block => {
    switch (b.t) {
      case "p":
        return {
          t: "p",
          from: b.id,
          style: b.style,
          fmt: b.fmt,
          mark: f(b.mark),
          list: b.list && { numId: b.list.numId, level: b.list.level, bullet: b.list.bullet, label: b.list.label, f: f(b.list.f) },
          items: b.items.map(item),
          lock: b.lock,
          section: b.section,
          dirty: false,
        };
      case "table":
        return {
          t: "table",
          from: b.id,
          style: b.style,
          grid: b.grid,
          borders: b.borders,
          align: b.align,
          indent: b.indent,
          lock: b.lock,
          dirty: false,
          rows: b.rows.map((r) => ({
            src: r.src,
            header: r.header,
            height: r.height,
            gridBefore: r.gridBefore,
            dirty: false,
            cells: r.cells.map((c) => ({
              src: c.src,
              span: c.span,
              vMerge: c.vMerge,
              rowSpan: c.rowSpan,
              width: c.width,
              shading: c.shading,
              borders: c.borders,
              vAlign: c.vAlign,
              blocks: c.blocks.map(block),
              dirty: false,
            })),
          })),
        };
      case "kept":
        return { t: "kept", id: b.id, kind: b.kind, blocks: b.blocks.map(block) };
    }
  };
  return blocks.map(block);
}

/** Algum bloco (ou item travado) mudou de lugar ou de conteúdo? */
const changed = (b: Block) => b.t !== "kept" && (b.dirty || b.from === undefined);

/** Corpo como edição para `writer_apply`: bloco intacto vai `keep`
 *  (também se só mudou de lugar); parágrafo mudado vai reescrito com a
 *  origem (`from`), e as duas partes de um parágrafo dividido também. */
export function toEdit(blocks: Block[]): BlockIn[] {
  return blocks.map(blockIn);
}

function blockIn(b: Block): BlockIn {
  if (b.t === "kept") return { t: "keep", id: b.id };
  if (!changed(b)) return { t: "keep", id: b.from! };
  if (b.t === "p") {
    return {
      t: "p",
      from: b.from ?? null,
      style: b.style ?? null,
      fmt: b.fmtSet ? b.fmt : null,
      list: listIn(b.list),
      items: b.items.map(itemIn),
    };
  }
  return { t: "table", from: b.from ?? null, grid: b.grid, rows: b.rows.map(rowIn) };
}

function listIn(l: List | undefined): ListIn | null {
  if (!l) return null;
  if (l.numId !== undefined && l.key === undefined) return { t: "num", numId: l.numId, level: l.level };
  return { t: "new", key: l.key ?? 0, bullet: l.bullet, level: l.level, restartOf: l.restartOf ?? null };
}

function itemIn(it: Item): InlineIn {
  switch (it.t) {
    case "text":
      return { t: "text", text: it.text, f: it.auto ? null : it.f, link: it.link ?? null, from: it.auto ? null : (it.from ?? null) };
    case "tab":
      return { t: "tab", f: it.auto ? null : it.f, from: it.auto ? null : (it.from ?? null) };
    case "br":
      return { t: "br", kind: it.kind };
    case "img":
      return { t: "img", src: it.src ?? null, part: it.part, w: it.w, h: it.h, alt: it.alt, link: it.link ?? null };
    case "keep":
      return { t: "keep", src: it.item.src };
  }
}

function rowIn(r: Row): RowIn {
  if (!r.dirty && r.src) return { t: "keep", src: r.src };
  return { t: "new", like: r.src ?? r.like ?? null, gridBefore: r.gridBefore, cells: r.cells.map(cellIn) };
}

function cellIn(c: Cell): CellIn {
  if (!c.dirty && c.src) return { t: "keep", src: c.src };
  return { t: "new", like: c.src ?? c.like ?? null, width: c.width ?? null, span: c.span, vMerge: c.vMerge, blocks: c.blocks.map(blockIn) };
}

/** Texto do parágrafo (busca, contagem de palavras). Travados contam pelo
 *  texto mostrado. */
export function paraText(p: Para): string {
  let s = "";
  for (const it of p.items) {
    if (it.t === "text") s += it.rev && !it.rev.insert ? "" : it.text;
    else if (it.t === "tab") s += "\t";
    else if (it.t === "br") s += "\n";
    else if (it.t === "keep" && it.item.t === "kept" && !it.item.kind.startsWith("hidden:")) s += it.item.text;
  }
  return s;
}

/** Todos os parágrafos, na ordem (inclusive dentro de tabelas). */
export function* paragraphs(blocks: Block[]): Generator<Para> {
  for (const b of blocks) {
    if (b.t === "p") yield b;
    else if (b.t === "table") for (const r of b.rows) for (const c of r.cells) yield* paragraphs(c.blocks);
    else yield* paragraphs(b.blocks);
  }
}

/** Palavras (R28): sequências de letras ou números, como o Word conta. */
export function countWords(text: string): number {
  return text.match(/[\p{L}\p{N}][\p{L}\p{N}\p{M}'’\-.]*/gu)?.length ?? 0;
}
