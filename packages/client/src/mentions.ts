// What the user chose with `@`: files, and models, agents and servers by their names. The text holds `@src/a.ts`, or `@"my notes.md"` when the path has a space.
// The server finds the files in the same way, in crates/ade-daemon/src/mentions.rs. A name has no quotes, also with a space.

/** Where something that was chosen stands in a text. `path` is its path or its name. */
export type Mention = { start: number; end: number; path: string };

const STARTS_AFTER = /[\p{White_Space}(]/u;
/** With one of these after it, the path goes on, so it is another one. */
const GOES_ON = /^\.?[\p{Alphabetic}\p{N}_\-/]/u;

export const mentionOf = (path: string): string => (/[\p{White_Space}"]/u.test(path) ? `@"${path}"` : `@${path}`);

export function mentionsIn(text: string, files: Iterable<string>, names: Iterable<string> = []): Mention[] {
  const paths = [...files].map((path) => ({ path, isName: false })).concat([...names].map((path) => ({ path, isName: true })));
  const found: Mention[] = [];
  if (paths.length === 0) return found;
  for (let at = text.indexOf("@"); at >= 0; at = text.indexOf("@", at + 1)) {
    if (at > 0 && !STARTS_AFTER.test(text[at - 1]!)) continue;
    const hasQuote = text[at + 1] === '"';
    let best: Mention | undefined;
    for (const { path, isName } of paths) {
      const quoted = hasQuote && !isName;
      const token = quoted ? `"${path}"` : path;
      const end = at + 1 + token.length;
      if (path === "" || end <= (best?.end ?? 0) || !text.startsWith(token, at + 1)) continue;
      if (quoted || !GOES_ON.test(text.slice(end, end + 3))) best = { start: at, end, path };
    }
    if (!best) continue;
    found.push(best);
    at = best.end - 1;
  }
  return found;
}
