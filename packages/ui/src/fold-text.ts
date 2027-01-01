// Text without what makes no difference for a search. crates/ade-daemon/src/search.rs does the same.

export type Folded = { text: string; /** Where each character of `text` begins in the original. */ from: number[]; /** And where it ends. */ to: number[] };

const COLOUR = /\u001B\[[^@-~]*[@-~]?/y;
const isSign = (letter: string) => letter === "*" || letter === "`";

/** The chat shows Markdown without its signs, so they only count when somebody asks for them. */
export function fold(original: string, signs: boolean): Folded {
  let text = "";
  const from: number[] = [];
  const to: number[] = [];
  const add = (letters: string, start: number, end: number) => {
    text += letters;
    for (let i = 0; i < letters.length; i++) {
      from.push(start);
      to.push(end);
    }
  };
  for (let at = 0; at < original.length; ) {
    COLOUR.lastIndex = at;
    const colour = original[at] === "\u001B" ? COLOUR.exec(original) : null;
    if (colour) {
      at += colour[0].length;
      continue;
    }
    const letter = String.fromCodePoint(original.codePointAt(at)!);
    const end = at + letter.length;
    if (/\s/.test(letter)) {
      if (!text.endsWith(" ")) add(" ", at, end);
    } else if (!isSign(letter) || signs) add(letter.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase(), at, end);
    at = end;
  }
  return { text, from, to };
}

export type Question = { text: string; signs: boolean };
export function asQuestion(words: string): Question {
  const signs = /[*`]/.test(words);
  return { text: fold(words.trim(), signs).text, signs };
}

/** Each place of the question in a text, from its start to its end. */
export function placesOf(question: Question, original: string): [start: number, end: number][] {
  if (question.text === "") return [];
  const { text, from, to } = fold(original, question.signs);
  const places: [number, number][] = [];
  for (let at = text.indexOf(question.text); at >= 0; at = text.indexOf(question.text, at + question.text.length)) {
    places.push([from[at]!, to[at + question.text.length - 1]!]);
  }
  return places;
}
