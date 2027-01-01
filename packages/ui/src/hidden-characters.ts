/**
 * Control characters, direction marks, invisible characters and spaces that only look like a space.
 * The parts of a normal emoji are left alone: "👩‍💻" is two pictures with an invisible joiner.
 */
const HIDDEN = new RegExp(
  "(?<!\\p{Extended_Pictographic})\\uFE0F|" +
  "(?<![\\p{Extended_Pictographic}\\p{Emoji_Modifier}\\uFE0F])\\u200D|\\u200D(?!\\p{Extended_Pictographic})|" +
  "(?![\\n\\t \\u3000\\u200D\\uFE0F])[\\p{Cc}\\p{Cf}\\p{Zl}\\p{Zp}\\p{Zs}\\p{Co}\\p{Cs}\\p{Default_Ignorable_Code_Point}\\u2800]",
  "gu",
);

const name = (character: string) => `<U+${character.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}>`;

/** The server writes the same names, into commands and changes. The end of a Windows line (CR LF) is in whole files, so it is no news. */
const NAMES = /<U\+(?!000D>(?:\n|$))[0-9A-F]{4,6}>/g;

/** Text from an agent with everything invisible made visible, and how many characters that were. */
export function showHidden(text: string): { text: string; count: number } {
  const shown = text.replace(HIDDEN, name);
  return { text: shown, count: shown.match(NAMES)?.length ?? 0 };
}

/** Text without what is invisible, and how many characters that were. The end of a Windows line and a wide space only change. */
export function withoutHidden(text: string): { text: string; count: number } {
  let count = 0;
  const clean = text.replace(/\r\n?/g, "\n").replace(/\p{Zs}/gu, (space) => (space === "\u3000" ? space : " ")).replace(HIDDEN, () => (count++, ""));
  return { text: clean, count };
}
