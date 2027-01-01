/**
 * Heights of all rows, with fast answers to "where does row i start?" and "which row is at y?".
 * A Fenwick tree: reading and changing one of 20,000 heights takes about 15 steps.
 */
export class HeightIndex {
  size = 0;
  #heights = new Float64Array(1024);
  #tree = new Float64Array(1025);
  #total = 0;

  get total(): number {
    return this.#total;
  }

  get(index: number): number {
    return this.#heights[index] ?? 0;
  }

  /** Change the number of rows. New rows get `estimate`. */
  resize(size: number, estimate: number): void {
    if (size === this.size) return;
    if (size > this.#heights.length || size < this.size || size - this.size > 64) {
      const heights = new Float64Array(Math.max(1024, 2 ** Math.ceil(Math.log2(size + 1))));
      heights.set(this.#heights.subarray(0, Math.min(this.size, size)));
      if (size > this.size) heights.fill(estimate, this.size, size);
      this.#heights = heights;
      this.size = size;
      this.#rebuild();
      return;
    }
    while (this.size < size) this.set(this.size++, estimate);
  }

  set(index: number, height: number): void {
    // The loop below would never end for some of them.
    if (!Number.isInteger(index) || index < 0 || index >= this.size) return;
    const change = height - this.#heights[index]!;
    if (change === 0) return;
    this.#heights[index] = height;
    this.#total += change;
    for (let i = index + 1; i < this.#tree.length; i += i & -i) this.#tree[i]! += change;
  }

  /** Distance from the top of the first row to the top of row `index`. */
  offset(index: number): number {
    let sum = 0;
    for (let i = Math.min(index, this.size); i > 0; i -= i & -i) sum += this.#tree[i]!;
    return sum;
  }

  /** The row that covers `offset`, or the nearest one. */
  at(offset: number): number {
    if (this.size === 0 || offset <= 0) return 0;
    let index = 0;
    let left = offset;
    for (let step = (this.#tree.length - 1) >>> 0; step > 0; step >>>= 1) {
      const next = index + step;
      if (next < this.#tree.length && this.#tree[next]! <= left) {
        index = next;
        left -= this.#tree[next]!;
      }
    }
    return Math.min(index, this.size - 1);
  }

  #rebuild(): void {
    const n = this.#heights.length;
    this.#tree = new Float64Array(n + 1);
    this.#total = 0;
    for (let i = 1; i <= n; i++) {
      this.#total += this.#heights[i - 1]!;
      this.#tree[i]! += this.#heights[i - 1]!;
      const parent = i + (i & -i);
      if (parent <= n) this.#tree[parent]! += this.#tree[i]!;
    }
  }
}
