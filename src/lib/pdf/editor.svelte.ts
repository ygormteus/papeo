// Estado do modo de edição do leitor (spec 37 R1, R9–R13): ferramenta, cor,
// espessura, seleção, anotações por página (pedidas ao trabalhador e
// descartadas a cada versão nova) e as ações que viram operações.

import { untrack } from "svelte";
import {
  pdfApi,
  type PdfAnnotKind,
  type PdfEdit,
  type PdfFieldValue,
  type PdfBox,
  type PdfFormField,
  type PdfMark,
  type PdfOp,
  type PdfPoint,
  type PdfPageAnnotation,
  type PdfRgb,
  type PdfTextRun,
} from "../api";

export type Tool =
  | "select"
  | "highlight"
  | "underline"
  | "strikeOut"
  | "squiggly"
  | "note"
  | "textBox"
  | "ink"
  | "rectangle"
  | "ellipse"
  | "line"
  | "arrow"
  /** Texto como conteúdo da página (R20). */
  | "text"
  /** Carimbo da assinatura escolhida (R17). */
  | "stamp"
  /** Trocar o texto de uma linha (R21, R22). */
  | "retext"
  /** Apagar área: retângulo por cima (R23). */
  | "erase";

/** Ferramentas que escrevem na página (texto e assinatura): cor própria. */
export const isWriting = (t: Tool): t is "text" | "stamp" => t === "text" || t === "stamp";

export const MARKUP_TOOLS: Tool[] = ["highlight", "underline", "strikeOut", "squiggly"];
export const isMarkup = (t: Tool): t is "highlight" | "underline" | "strikeOut" | "squiggly" => MARKUP_TOOLS.includes(t);

export const PALETTE: PdfRgb[] = [
  { r: 1, g: 0.85, b: 0 },
  { r: 0.4, g: 0.85, b: 0.3 },
  { r: 0.3, g: 0.75, b: 1 },
  { r: 1, g: 0.45, b: 0.7 },
  { r: 0.9, g: 0.1, b: 0.1 },
  { r: 0.1, g: 0.3, b: 0.85 },
  { r: 0, g: 0, b: 0 },
];
const YELLOW = PALETTE[0];
const RED = PALETTE[4];
const BLACK = PALETTE[6];
export const WHITE: PdfRgb = { r: 1, g: 1, b: 1 };

export const WIDTHS = [1, 2, 4, 8];
export const SIZES = [9, 11, 14, 18, 24];

export interface Selected {
  page: number;
  index: number;
}

export interface EditorHooks {
  /** Estado da edição devolvido pelo backend. */
  changed: (e: PdfEdit) => void;
  /** Código de erro de uma operação recusada. */
  failed: (code: string) => void;
  /** PDF com assinatura digital: confirmar antes da primeira alteração (R8). */
  confirmSigned: () => Promise<boolean>;
  /** Primeira anotação sem autor guardado: perguntar o nome (R12).
   *  `null` se a pessoa cancelar. */
  askAuthor: () => Promise<string | null>;
  /** PDF inserido com senha (spec 46 R20): pede a senha e confere cada
   *  tentativa com `check` (o erro a mostrar, ou `null` quando terminou);
   *  `false` se a pessoa cancelar. */
  sourcePassword?: (check: (password: string) => Promise<string | null>) => Promise<boolean>;
}

/** Senha do PDF inserido: falta ou está errada (spec 46 R20). */
const SOURCE_PASSWORD = ["sourceEncrypted", "sourceWrongPassword"];

export class PdfEditor {
  on = $state(false);
  tool = $state<Tool>("select");
  /** Cor de cada família: marcação começa amarela, o resto vermelho. */
  markColor = $state<PdfRgb>(YELLOW);
  drawColor = $state<PdfRgb>(RED);
  writeColor = $state<PdfRgb>(BLACK);
  eraseColor = $state<PdfRgb>(WHITE);
  /** Trechos de texto por página (ferramenta "Editar texto"), da versão
   *  em que foram lidos. */
  runs = $state.raw<Map<number, { rev: number; list: PdfTextRun[] }>>(new Map());
  private runsPending = new Map<string, Promise<void>>();
  /** Assinatura escolhida para carimbar e a proporção dela (largura/altura). */
  stamp = $state.raw<{ mark: PdfMark; aspect: number } | null>(null);
  width = $state(2);
  size = $state(11);
  selected = $state<Selected | null>(null);
  /** Pedido de editar o texto da anotação (Enter no teclado). */
  textRequest = $state<Selected | null>(null);
  busy = $state(false);
  /** Anotações por página, da versão `rev` (pedidas sob demanda). */
  annots = $state.raw<Map<number, PdfPageAnnotation[]>>(new Map());
  /** Campos por página e a versão em que foram lidos: a lista anterior fica
   *  à vista até a nova chegar (os controles não piscam a cada valor). */
  fields = $state.raw<Map<number, { rev: number; list: PdfFormField[] }>>(new Map());
  /** Versão do documento (reativa: a camada de texto relê os trechos). */
  rev = $state(-1);
  private pending = new Map<number, Promise<void>>();
  private fieldsPending = new Map<string, Promise<void>>();
  /** Quem espera a alteração em andamento acabar (campos na fila). */
  private waiters: (() => void)[] = [];
  /** `undefined` ainda não lido; `null` nunca perguntado. */
  private author: string | null | undefined;
  private signedOk = false;
  signed = false;

  constructor(private hooks: EditorHooks) {}

  get color(): PdfRgb {
    if (isMarkup(this.tool)) return this.markColor;
    if (this.tool === "erase") return this.eraseColor;
    return isWriting(this.tool) ? this.writeColor : this.drawColor;
  }

  setColor(c: PdfRgb) {
    if (isMarkup(this.tool)) this.markColor = c;
    else if (this.tool === "erase") this.eraseColor = c;
    else if (isWriting(this.tool)) this.writeColor = c;
    else this.drawColor = c;
  }

  /** Nova versão do documento: as anotações lidas valem até ela. */
  sync(rev: number) {
    // Lido sem dependência: o efeito que chama não roda de novo por isso.
    if (rev === untrack(() => this.rev)) return;
    this.rev = rev;
    this.pending.clear();
    this.annots = new Map();
  }

  /** Pede os campos da página (uma vez por versão). */
  loadFields(page: number): Promise<void> {
    if (this.fields.get(page)?.rev === this.rev) return Promise.resolve();
    const rev = this.rev;
    const key = `${page}:${rev}`;
    const running = this.fieldsPending.get(key);
    if (running) return running;
    const p = pdfApi
      .fields(page)
      .then((list) => {
        if (rev !== this.rev) return;
        const next = new Map(this.fields);
        next.set(page, { rev, list });
        this.fields = next;
      })
      .finally(() => this.fieldsPending.delete(key));
    this.fieldsPending.set(key, p);
    return p;
  }

  /** Pede os trechos de texto da página (uma vez por versão). */
  loadRuns(page: number): Promise<void> {
    if (this.runs.get(page)?.rev === this.rev) return Promise.resolve();
    const rev = this.rev;
    const key = `${page}:${rev}`;
    const running = this.runsPending.get(key);
    if (running) return running;
    const p = pdfApi
      .textRuns(page)
      .then((list) => {
        if (rev !== this.rev) return;
        const next = new Map(this.runs);
        next.set(page, { rev, list });
        this.runs = next;
      })
      .finally(() => this.runsPending.delete(key));
    this.runsPending.set(key, p);
    return p;
  }

  /** Pede as anotações da página (uma vez por versão). */
  load(page: number): Promise<void> {
    if (this.annots.has(page)) return Promise.resolve();
    const running = this.pending.get(page);
    if (running) return running;
    const rev = this.rev;
    const p = pdfApi
      .annots(page)
      .then((list) => {
        if (rev !== this.rev) return;
        const next = new Map(this.annots);
        next.set(page, list);
        this.annots = next;
      })
      .finally(() => {
        if (this.pending.get(page) === p) this.pending.delete(page);
      });
    this.pending.set(page, p);
    return p;
  }

  find(s: Selected | null): PdfPageAnnotation | null {
    if (!s) return null;
    return this.annots.get(s.page)?.find((a) => a.index === s.index) ?? null;
  }

  private async allowed(): Promise<boolean> {
    if (!this.signed || this.signedOk) return true;
    this.signedOk = await this.hooks.confirmSigned();
    return this.signedOk;
  }

  /** Autor das anotações novas: pergunta na primeira vez (R12). */
  /** `undefined` se a pessoa cancelou. Erro do backend (app bloqueado)
   *  sobe sem perguntar. */
  private async authorName(): Promise<string | undefined> {
    if (this.author === undefined) this.author = await pdfApi.author();
    if (this.author !== null) return this.author;
    const name = await this.hooks.askAuthor();
    if (name === null) return undefined;
    this.author = await pdfApi.setAuthor(name);
    return this.author;
  }

  /** Fim da alteração em andamento: acorda quem esperava. */
  private release() {
    this.busy = false;
    const waiting = this.waiters;
    this.waiters = [];
    for (const wake of waiting) wake();
  }

  /** Estado novo do backend: a lista lida passa a valer para ele já. */
  private changed(e: PdfEdit) {
    this.hooks.changed(e);
    this.sync(e.rev);
  }

  /** Uma alteração por vez: `busy` vale desde antes das perguntas (assinatura,
   *  autor), para dois gestos seguidos não abrirem duas perguntas. Com
   *  `wait`, espera a vez em vez de desistir (valor de campo digitado não
   *  se perde). */
  private run(prepare: () => Promise<PdfOp | null>, wait = false): Promise<boolean> {
    return this.exec(async () => {
      const op = await prepare();
      return op ? pdfApi.edit(op) : null;
    }, wait);
  }

  /** Uma chamada que muda o documento (`null`: nada mudou). */
  private async exec(call: () => Promise<PdfEdit | null>, wait = false): Promise<boolean> {
    if (this.busy && !wait) return false;
    while (this.busy) await new Promise<void>((wake) => this.waiters.push(wake));
    this.busy = true;
    try {
      if (!(await this.allowed())) return false;
      const e = await call();
      if (!e) return false;
      this.changed(e);
      return true;
    } catch (e) {
      this.hooks.failed(String(e));
      return false;
    } finally {
      this.release();
    }
  }

  /** Espera a alteração em andamento (e as da fila) acabar. */
  async settle(): Promise<void> {
    while (this.busy) await new Promise<void>((wake) => this.waiters.push(wake));
  }

  /** Valor de um campo de formulário (R15); espera a vez. */
  setField(name: string, value: PdfFieldValue): Promise<boolean> {
    return this.run(async () => ({ op: "setField", name, value }), true);
  }

  /** Aplica uma operação; `false` se foi recusada ou cancelada. */
  apply(op: PdfOp): Promise<boolean> {
    return this.run(async () => op);
  }

  /** Texto como conteúdo da página, com canto superior esquerdo em `at`. */
  addText(page: number, at: PdfPoint, text: string): Promise<boolean> {
    // Espera a vez (o texto digitado não se perde com outra alteração em
    // andamento).
    const op: PdfOp = { op: "addText", page, at, text, size: this.size, color: this.writeColor };
    return this.run(async () => op, true);
  }

  /** Troca o texto do trecho (R21); espera a vez. */
  replaceText(page: number, run: number, text: string): Promise<boolean> {
    return this.run(async () => ({ op: "replaceText", page, run, text }), true);
  }

  /** Cobre o trecho com a cor do fundo e escreve o texto novo por cima,
   *  na mesma linha de base (R22). Duas operações: desfazer volta uma de
   *  cada vez. */
  async coverAndWrite(page: number, run: PdfTextRun, text: string): Promise<boolean> {
    const [x0, y0, x1, y1] = run.rect;
    const pad = Math.max(1, run.size * 0.08);
    const rect = { x: x0 - pad, y: y0 - pad, w: x1 - x0 + 2 * pad, h: y1 - y0 + 2 * pad };
    const covered = await this.run(async () => ({ op: "cover", page, rect, color: run.background }), true);
    if (!covered || !text.trim()) return covered;
    return this.run(
      async () => ({ op: "addText", page, at: run.at, text, size: Math.round(run.size * 10) / 10, color: run.color }),
      true,
    );
  }

  /** Apaga a área (R23): retângulo da cor escolhida por cima. */
  erase(page: number, rect: PdfBox): Promise<boolean> {
    return this.apply({ op: "cover", page, rect, color: this.eraseColor });
  }

  /** Carimba a assinatura escolhida em `rect`. */
  placeStamp(page: number, rect: PdfBox): Promise<boolean> {
    const s = this.stamp;
    if (!s) return Promise.resolve(false);
    return this.apply({ op: "stamp", page, rect, color: this.writeColor, mark: s.mark });
  }

  // ---- páginas (R24, R25) ----

  /** Gira as páginas: 1 quarto de volta no sentido horário, 3 no anti. */
  rotatePages(pages: number[], quarters: 1 | 3): Promise<boolean> {
    return this.apply({ op: "rotatePages", pages, quarters });
  }

  deletePages(pages: number[]): Promise<boolean> {
    return this.apply({ op: "deletePages", pages });
  }

  /** Põe as páginas juntas na posição `to` da lista sem elas. */
  movePages(pages: number[], to: number): Promise<boolean> {
    return this.apply({ op: "movePages", pages, to });
  }

  duplicatePages(pages: number[]): Promise<boolean> {
    return this.apply({ op: "duplicatePages", pages });
  }

  insertBlank(at: number, width: number, height: number): Promise<boolean> {
    return this.apply({ op: "insertBlank", at, width, height });
  }

  /** Páginas de outro PDF (diálogo do sistema) a partir de `at`. */
  async insertFrom(at: number): Promise<boolean> {
    let code = "";
    /** Uma tentativa: o código de senha volta em `code`, o resto vira aviso. */
    const attempt = (password?: string) =>
      this.exec(async () => {
        try {
          return await pdfApi.insertFrom(at, password);
        } catch (e) {
          if (!SOURCE_PASSWORD.includes(String(e))) throw e;
          code = String(e);
          return null;
        }
      });
    if (await attempt()) return true;
    const ask = this.hooks.sourcePassword;
    if (code !== "sourceEncrypted" || !ask) return false;
    let ok = false;
    await ask(async (password) => {
      code = "";
      ok = await attempt(password);
      return code === "sourceWrongPassword" ? code : null;
    });
    return ok;
  }

  add(page: number, kind: PdfAnnotKind, color = this.color): Promise<boolean> {
    return this.run(async () => {
      const author = await this.authorName();
      if (author === undefined) return null;
      return { op: "addAnnotation", page, annotation: { kind, color, author: author || null } };
    });
  }

  /** Troca a anotação `s` (mesma posição na lista). */
  async replace(s: Selected, kind: PdfAnnotKind, color: PdfRgb, author: string): Promise<boolean> {
    return this.apply({
      op: "replaceAnnotation",
      page: s.page,
      index: s.index,
      annotation: { kind, color, author: author || null },
    });
  }

  async remove(s: Selected): Promise<boolean> {
    const ok = await this.apply({ op: "deleteAnnotation", page: s.page, index: s.index });
    if (ok) this.selected = null;
    return ok;
  }

  async undo() {
    if (this.busy) return;
    this.busy = true;
    try {
      this.changed(await pdfApi.undo());
      this.selected = null;
    } catch (e) {
      this.hooks.failed(String(e));
    } finally {
      this.release();
    }
  }

  async redo() {
    if (this.busy) return;
    this.busy = true;
    try {
      this.changed(await pdfApi.redo());
      this.selected = null;
    } catch (e) {
      this.hooks.failed(String(e));
    } finally {
      this.release();
    }
  }
}
