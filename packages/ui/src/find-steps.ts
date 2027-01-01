import type { Found } from "@ade/client";
import type { Spot } from "./find-marks.ts";

const sizeOf = ({ count, output }: Found) => count + (output ? 1 : 0);

/** All places, by their number. A row can have several, and its output is its last one. */
export class Places {
  readonly total: number;
  /** The number of the first place of each row. */
  #first: number[] = [];
  #finds: Found[];

  constructor(finds: Found[]) {
    this.#finds = finds;
    let total = 0;
    for (const find of finds) {
      this.#first.push(total);
      total += sizeOf(find);
    }
    this.total = total;
  }

  at(number: number): Spot {
    let i = this.#finds.length - 1;
    while (this.#first[i]! > number) i--;
    const { row, count } = this.#finds[i]!;
    const nth = number - this.#first[i]!;
    return { row, nth, output: nth === count };
  }

  /** The first place in the last row that is not after this one. When all are after it, the first of all. */
  near(row: number): number {
    const i = this.#finds.findLastIndex((find) => find.row <= row);
    return this.#first[i] ?? 0;
  }

  /** The same place after another search, when it is still there. */
  again({ row, nth, output }: Spot): number | undefined {
    const i = this.#finds.findIndex((find) => find.row === row);
    const find = this.#finds[i];
    if (!find || (output && !find.output) || (!output && nth >= find.count)) return undefined;
    return this.#first[i]! + (output ? find.count : nth);
  }
}
