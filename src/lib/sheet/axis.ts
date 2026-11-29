// Posições de linhas ou colunas: tamanho padrão com exceções esparsas.
// `start(i)` e `at(pos)` rodam em O(log n) sobre as exceções, então uma
// planilha de 1 milhão de linhas não guarda um número por linha.

export class Axis {
  private def: number;
  private over = new Map<number, number>();
  private idx: number[] = [];
  /** `delta[k]` = soma de (tamanho − padrão) das exceções `idx[0..k)`. */
  private delta: number[] = [0];
  private dirty = false;

  constructor(def: number) {
    this.def = def;
  }

  get size(): number {
    return this.def;
  }

  setDefault(def: number) {
    if (def === this.def) return;
    this.def = def;
    this.dirty = true;
  }

  /** Define (ou, com `null`, remove) o tamanho próprio de `i`. */
  set(i: number, px: number | null) {
    if (px == null || px === this.def) {
      if (this.over.delete(i)) this.dirty = true;
    } else if (this.over.get(i) !== px) {
      this.over.set(i, px);
      this.dirty = true;
    }
  }

  /** Remove as exceções de `a..=b` (antes de reaplicar as que vieram do backend). */
  clearRange(a: number, b: number) {
    if (b - a > this.over.size) {
      for (const k of [...this.over.keys()]) if (k >= a && k <= b) this.over.delete(k);
    } else {
      for (let i = a; i <= b; i++) this.over.delete(i);
    }
    this.dirty = true;
  }

  clear() {
    this.over.clear();
    this.dirty = true;
  }

  private build() {
    if (!this.dirty) return;
    this.dirty = false;
    this.idx = [...this.over.keys()].sort((a, b) => a - b);
    this.delta = [0];
    let sum = 0;
    for (const i of this.idx) {
      sum += (this.over.get(i) ?? this.def) - this.def;
      this.delta.push(sum);
    }
  }

  /** Quantas exceções existem antes de `i`. */
  private before(i: number): number {
    let lo = 0;
    let hi = this.idx.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (this.idx[mid] < i) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  sizeOf(i: number): number {
    return this.over.get(i) ?? this.def;
  }

  /** Deslocamento do início do item `i`, em px. */
  start(i: number): number {
    this.build();
    return i * this.def + this.delta[this.before(i)];
  }

  end(i: number): number {
    return this.start(i) + this.sizeOf(i);
  }

  /** Índice do item que contém a posição `pos` (px, ≥ 0). */
  at(pos: number): number {
    this.build();
    if (pos <= 0) return 0;
    let lo = 0;
    let hi = 2_000_000;
    // Maior i com start(i) <= pos.
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (this.start(mid) <= pos) lo = mid;
      else hi = mid - 1;
    }
    return lo;
  }
}
