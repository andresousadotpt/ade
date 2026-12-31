/** One piece of a Markdown message. A finished block never changes again. */
export type Block = { source: string; code: boolean; open: boolean };

const FENCE = /^(\s*)(`{3,}|~{3,})(.*)$/;

/**
 * Splits a growing message into blocks. Each update reads only the new text, so a long message
 * costs no more than its last block.
 */
export class BlockStream {
  #text = "";
  #blocks: Block[] = [];
  #blockStart = 0;
  /** Start of the first line that is not read yet. */
  #line = 0;
  #blank = false;
  #fence: { mark: string; top: boolean } | undefined;

  update(text: string): Block[] {
    // The same message with more at the end is the normal case. Anything else starts again.
    const old = this.#text;
    if (text.length < old.length || !text.startsWith(old.slice(-64), Math.max(0, old.length - 64))) this.#reset();
    this.#text = text;
    for (let end = text.indexOf("\n", this.#line); end >= 0; end = text.indexOf("\n", this.#line)) {
      this.#readLine(text.slice(this.#line, end), this.#line, end + 1);
      this.#line = end + 1;
    }
    // The first character of an unfinished line is enough to know that a new block began.
    if (this.#blank && this.#line < text.length && !/\s/.test(text[this.#line]!)) this.#finish(this.#line);
    if (this.#blockStart >= text.length) return [...this.#blocks];
    return [...this.#blocks, { source: text.slice(this.#blockStart), code: this.#fence?.top === true, open: true }];
  }

  #readLine(line: string, start: number, end: number): void {
    if (this.#fence) {
      const close = FENCE.exec(line);
      if (!close || close[3]!.trim() || !close[2]!.startsWith(this.#fence.mark)) return;
      const { top } = this.#fence;
      this.#fence = undefined;
      if (top) this.#finish(end, true);
      return;
    }
    if (line.trim() === "") {
      this.#blank = true;
      return;
    }
    // An indented line after a blank one still belongs to the list above it.
    if (this.#blank && !/^\s/.test(line)) this.#finish(start);
    this.#blank = false;
    const fence = FENCE.exec(line);
    if (!fence || (fence[2]!.startsWith("`") && fence[3]!.includes("`"))) return;
    const top = fence[1] === "";
    if (top) this.#finish(start);
    this.#fence = { mark: fence[2]!, top };
  }

  #finish(end: number, code = false): void {
    this.#blank = false;
    const source = this.#text.slice(this.#blockStart, end);
    if (source.trim()) this.#blocks.push({ source, code, open: false });
    this.#blockStart = end;
  }

  #reset(): void {
    this.#blocks = [];
    this.#blockStart = this.#line = 0;
    this.#blank = false;
    this.#fence = undefined;
  }
}

/** The text inside a fenced block, without the fences. */
export function codeText({ source, open }: Block): string {
  const start = source.indexOf("\n") + 1;
  if (start === 0) return "";
  if (open) return source.slice(start);
  const end = source.trimEnd().lastIndexOf("\n");
  return end <= start ? "" : source.slice(start, end);
}

/** Cuts text at line ends into pieces of about `size`. All but the last stay the same while text is added. */
export function chunks(text: string, size = 2_000): string[] {
  const parts: string[] = [];
  let start = 0;
  while (text.length - start > size) {
    const end = text.indexOf("\n", start + size);
    if (end < 0) break;
    parts.push(text.slice(start, end + 1));
    start = end + 1;
  }
  parts.push(text.slice(start));
  return parts;
}
