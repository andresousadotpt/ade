// Compares the text that the page shows with the text that the server has.
// The page may draw Markdown and add labels, so exact equality is too strict, and "contains" is too
// loose: it would accept a repeated piece at the end. This removes punctuation, then explains every extra letter.

const letters = (s: string) => s.normalize("NFC").replace(/[^\p{L}\p{M}\p{N}\p{Extended_Pictographic}]/gu, "")
/** What stays readable after Markdown is drawn. */
const drawn = (s: string) => letters(s
  .replace(/^\s*(```|~~~).*$/gm, "")
  .replace(/^\s*\d+[.)]\s/gm, "")
  .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1"))

const shape = (before: string, after: string) => `${before}|${after}`.replace(/\p{N}+/gu, "0")

function around(server: string, page: string): { before: string; after: string } | null {
  const shown = letters(page)
  for (const text of [letters(server), drawn(server)]) {
    const at = shown.indexOf(text)
    if (at >= 0) return { before: shown.slice(0, at), after: shown.slice(at + text.length) }
  }
  return null
}

/** Labels that rows have around their text, learned from rows that nothing happened to. */
export function learnLabels(rows: { server: string; page: string }[]): Set<string> {
  return new Set(rows.flatMap((r) => {
    const extra = around(r.server, r.page)
    return extra ? [shape(extra.before, extra.after)] : []
  }))
}

/** Null when the row is right, otherwise what is wrong with it. */
export function rowProblem(server: string, page: string, labels: Set<string>): string | null {
  const extra = around(server, page)
  if (!extra) {
    const [want, got] = [drawn(server), letters(page)]
    let same = 0
    while (same < want.length && want[same] === got[same]) same++
    return `text differs: ${want.length} characters on the server, ${got.length} on the page, same for the first ${same}`
  }
  if ((!extra.before && !extra.after) || labels.has(shape(extra.before, extra.after))) return null
  const own = letters(server)
  for (const piece of [extra.before, extra.after]) {
    if (piece.length > 40 || (piece && own.includes(piece))) return `the page shows ${piece.length} characters more than the server has`
  }
  return null // A short label that is not part of the text, such as "typing".
}
