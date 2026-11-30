// Busca no documento (spec 36 R3): pede lotes de páginas ao backend, acumula os
// resultados e guarda o atual. Cada consulta nova (ou fechar) cancela a
// anterior por um contador de geração: respostas atrasadas são ignoradas.

import { pdfApi, type PdfFind } from "../api";

export type PdfHit = PdfFind["hits"][number];

/** Ao passar disto, para de acumular e o contador mostra "5000+". */
export const MAX_HITS = 5000;
export const DEBOUNCE_MS = 200;

const errorCode = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : "");

export class PdfSearch {
  open = $state(false);
  query = $state("");
  hits = $state.raw<PdfHit[]>([]);
  /** Resultado atual (índice em `hits`), -1 até haver um. */
  index = $state(-1);
  searching = $state(false);
  truncated = $state(false);
  error = $state<"" | "tooLong" | "failed">("");
  /** Sobe a cada pedido de abrir a barra (Ctrl/⌘+F), para refocar o campo. */
  focusTick = $state(0);

  /** Índices de `hits` por página. */
  byPage = $derived.by(() => {
    const m = new Map<number, number[]>();
    this.hits.forEach((h, i) => {
      const list = m.get(h.page);
      if (list) list.push(i);
      else m.set(h.page, [i]);
    });
    return m;
  });

  private gen = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private pending = false;
  /** Último lote pedido: no máximo um por janela no trabalhador (digitar com
   *  pausas não enfileira lotes de consultas abandonadas na frente dos
   *  desenhos). */
  private inflight: Promise<unknown> = Promise.resolve();

  /** Página corrente (base 0): o resultado atual parte dela. */
  private currentPage: () => number;
  /** Leva a visualização ao resultado. */
  private reveal: (hit: PdfHit) => void;

  constructor(currentPage: () => number, reveal: (hit: PdfHit) => void) {
    this.currentPage = currentPage;
    this.reveal = reveal;
  }

  show() {
    this.open = true;
    this.focusTick++;
    if (this.query.trim() && !this.hits.length && !this.searching && !this.error) this.start();
  }

  /** Fecha e limpa os realces; o texto da consulta fica para a próxima vez. */
  close() {
    this.cancel();
    this.open = false;
    this.clear();
  }

  /** O documento mudou (páginas): busca de novo a mesma consulta. */
  refresh() {
    this.cancel();
    this.clear();
    if (this.query.trim()) this.start();
  }

  /** O texto da consulta mudou: recomeça depois de uma pausa na digitação. */
  input() {
    this.cancel();
    this.clear();
    if (!this.query.trim()) return;
    this.searching = true;
    this.pending = true;
    this.timer = setTimeout(() => this.start(), DEBOUNCE_MS);
  }

  /** Enter / Shift+Enter e as setas. */
  step(dir: 1 | -1) {
    if (this.pending) {
      this.start();
      return;
    }
    const n = this.hits.length;
    if (!n) return;
    this.index = this.index < 0 ? (dir > 0 ? 0 : n - 1) : (this.index + dir + n) % n;
    this.reveal(this.hits[this.index]);
  }

  private cancel() {
    this.gen++;
    clearTimeout(this.timer);
    this.timer = undefined;
    this.pending = false;
    this.searching = false;
  }

  private clear() {
    this.hits = [];
    this.index = -1;
    this.truncated = false;
    this.error = "";
  }

  private start() {
    clearTimeout(this.timer);
    this.timer = undefined;
    this.pending = false;
    const q = this.query;
    if (!q.trim()) {
      this.searching = false;
      return;
    }
    this.gen++;
    this.searching = true;
    void this.run(q, this.gen, this.currentPage());
  }

  /** Escolhe o 1º resultado a partir da página `from` (ou, no fim, volta ao começo). */
  private pick(from: number, done: boolean) {
    if (this.index >= 0 || !this.hits.length) return;
    const i = this.hits.findIndex((h) => h.page >= from);
    if (i >= 0) this.index = i;
    // Cortado antes da página corrente: não leva ao começo do documento.
    else if (done && !this.truncated) this.index = 0;
    else return;
    this.reveal(this.hits[this.index]);
  }

  private async run(q: string, gen: number, startPage: number) {
    let from: number | null = 0;
    try {
      while (from !== null) {
        const at: number = from;
        const ask = this.inflight.then(() => (gen === this.gen ? pdfApi.find(q, at) : null));
        this.inflight = ask.catch(() => {});
        const r: PdfFind | null = await ask;
        if (gen !== this.gen || !r) return;
        let all = r.hits.length ? [...this.hits, ...r.hits] : this.hits;
        from = r.next;
        if (all.length > MAX_HITS) {
          all = all.slice(0, MAX_HITS);
          this.truncated = true;
          from = null;
        }
        this.hits = all;
        this.pick(startPage, from === null);
      }
      this.searching = false;
    } catch (e) {
      if (gen !== this.gen) return;
      this.searching = false;
      this.error = errorCode(e) === "queryTooLong" ? "tooLong" : "failed";
    }
  }
}
