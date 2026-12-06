// Contrato da janela de documento (spec 50): o modelo que `writer_doc`
// devolve e a edição que `writer_apply` recebe (`src-tauri/src/writer.rs`).
// Medidas como no arquivo: twips (1/20 pt), meios-pontos, EMU (1/12700 pt).

/** Intervalo de bytes no XML de origem: identifica o item original. */
export type Src = [number, number];

/** Formatação de trecho, resolvida (estilos e padrões já aplicados). */
export interface RunFmt {
  font?: string;
  /** Meios-pontos (`22` = 11 pt). */
  size?: number;
  bold?: boolean;
  italic?: boolean;
  /** `single`, `double`, `wave`… */
  underline?: string;
  strike?: boolean;
  dstrike?: boolean;
  /** `RRGGBB`. */
  color?: string;
  highlight?: string;
  /** `0` normal, `1` sobrescrito, `2` subscrito. */
  vert?: number;
  caps?: boolean;
  smallCaps?: boolean;
  hidden?: boolean;
  lang?: string;
  style?: string;
}

/** Formatação de parágrafo, resolvida. */
export interface ParaFmt {
  /** `0` esquerda, `1` centro, `2` direita, `3` justificado. */
  align: number;
  indLeft: number;
  indRight: number;
  /** Positivo recua a primeira linha; negativo é deslocamento. */
  indFirst: number;
  before: number;
  after: number;
  /** Altura e regra (`0` múltiplo de 240, `1` no mínimo, `2` exata). */
  line: [number, number] | null;
  keepNext: boolean;
  keepLines: boolean;
  pageBreakBefore: boolean;
  widowControl: boolean;
  outline: number | null;
  shading: string | null;
  bidi: boolean;
}

export type MarkKind = "bookmarkStart" | "bookmarkEnd" | "commentStart" | "commentEnd" | "other";

/** Itens de um parágrafo; `f` aponta para `DocOut.fmts`. */
export type InlineOut =
  | { t: "text"; text: string; f: number; link?: number; rev?: { insert: boolean; author: string }; src: Src }
  | { t: "tab"; f: number; src: Src }
  | { t: "br"; kind: "line" | "page" | "column"; src: Src }
  | { t: "img"; part: string; w: number; h: number; floating: boolean; alt: string; link?: number; src: Src }
  | { t: "note"; foot: boolean; id: number; number: number; f: number; src: Src }
  | { t: "comment"; id: number; src: Src }
  | { t: "mark"; kind: MarkKind; id?: number; name?: string; src: Src }
  /** Travado (R12): campo, controle de conteúdo, forma… pelo último resultado. */
  | { t: "kept"; kind: string; text: string; f: number; src: Src };

export interface Border {
  style: string;
  /** Oitavos de ponto. */
  size: number;
  color?: string;
}

export interface Borders {
  top?: Border;
  left?: Border;
  bottom?: Border;
  right?: Border;
  insideH?: Border;
  insideV?: Border;
}

export interface CellOut {
  src: Src;
  span: number;
  /** `0` sem mescla, `1` começa, `2` continua. */
  vMerge: number;
  rowSpan: number;
  width?: number;
  shading?: string;
  borders: Borders;
  /** `0` em cima, `1` no meio, `2` embaixo. */
  vAlign: number;
  blocks: BlockOut[];
}

export interface RowOut {
  src: Src;
  header: boolean;
  cantSplit: boolean;
  height?: [number, boolean];
  gridBefore: number;
  cells: CellOut[];
}

export interface ListOut {
  numId: number;
  level: number;
  label: string;
  bullet: boolean;
  f: number;
}

export type Lock = "revision" | "field";

export type BlockOut =
  | {
      t: "p";
      id: number;
      style?: string;
      fmt: ParaFmt;
      /** Formatação da marca de parágrafo (altura da linha vazia). */
      mark: number;
      list?: ListOut;
      items: InlineOut[];
      lock?: Lock;
      /** Termina uma seção. */
      section: boolean;
    }
  | {
      t: "table";
      id: number;
      style?: string;
      grid: number[];
      borders: Borders;
      align: number;
      indent: number;
      rows: RowOut[];
      lock?: Lock;
    }
  | { t: "kept"; id: number; kind: string; blocks: BlockOut[] };

export interface StyleOut {
  id: string;
  name: string;
  /** `p` parágrafo, `c` caractere, `t` tabela, `n` numeração. */
  kind: "p" | "c" | "t" | "n";
  priority: number | null;
  hidden: boolean;
  quick: boolean;
  /** Estilo do parágrafo seguinte (Enter no fim). */
  next?: string;
}

/** Parágrafo sem formatação direta com o estilo; `run` aponta para `fmts`. */
export interface LookOut {
  fmt: ParaFmt;
  run: number;
}

export interface DocOut {
  fmts: RunFmt[];
  body: BlockOut[];
  /** Cabeçalho e rodapé padrão da primeira seção. */
  header: BlockOut[];
  footer: BlockOut[];
  notes: { foot: boolean; id: number; blocks: BlockOut[] }[];
  comments: { id: number; author: string; initials: string; date: string | null; blocks: BlockOut[] }[];
  styles: StyleOut[];
  /** Alvos dos links (`InlineOut.link` aponta para cá). */
  links: { url?: string; anchor?: string }[];
  /** Tamanho e margens (`[cima, direita, baixo, esquerda]`) em twips. */
  sections: { width: number; height: number; margins: [number, number, number, number] }[];
  trackRevisions: boolean;
  defaultTab: number;
  /** Por estilo de parágrafo (`""`: o padrão), com os embutidos. */
  looks: Record<string, LookOut>;
}

export interface WriterMeta {
  title: string;
  path: string | null;
  modified: boolean;
  /** Anexo aberto para ver (R19): só leitura até "Editar". */
  readOnly: boolean;
  attachment: boolean;
  trackRevisions: boolean;
  lang: string;
}

// ---- edição (writer_apply) ----

export type ListIn =
  | { t: "num"; numId: number; level: number }
  | { t: "new"; key: number; bullet: boolean; level: number; restartOf: number | null };

export type InlineIn =
  | { t: "text"; text: string; f: RunFmt | null; link: number | null; from: Src | null }
  | { t: "tab"; f: RunFmt | null; from: Src | null }
  | { t: "br"; kind: "line" | "page" | "column" }
  | { t: "keep"; src: Src }
  | { t: "img"; src: Src | null; part: string; w: number; h: number; alt: string; link: number | null };

export type CellIn =
  | { t: "keep"; src: Src }
  | { t: "new"; like: Src | null; width: number | null; span: number; vMerge: number; blocks: BlockIn[] };

export type RowIn = { t: "keep"; src: Src } | { t: "new"; like: Src | null; gridBefore: number; cells: CellIn[] };

export type BlockIn =
  | { t: "keep"; id: number }
  | { t: "p"; from: number | null; style: string | null; fmt: ParaFmt | null; list: ListIn | null; items: InlineIn[] }
  | { t: "table"; from: number | null; grid: number[]; rows: RowIn[] };

export interface PickedImage {
  /** `new:<n>`: imagem da sessão (bytes por `writer_image`). */
  part: string;
  width: number;
  height: number;
}
