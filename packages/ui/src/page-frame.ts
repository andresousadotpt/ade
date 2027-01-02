import { cleanPage, type CleanPage } from "./page-clean.ts";

// What is in the frame of a page of an agent. docs/pages.md is the contract.

/** What can't be in a page. The server refuses it already. crates/ade-daemon/src/shown_page.rs has the same names. */
const REFUSED = ["a", "animate", "animatecolor", "animatemotion", "animatetransform", "applet", "area", "audio", "base", "discard", "embed", "fencedframe", "form", "frame", "frameset", "iframe", "link", "marquee", "math", "meta", "object", "portal", "script", "set", "template", "video", "webview"];
/** A browser reads the name of an element from the letter after `<` to the next space, `/` or `>`. */
const WRONG = new RegExp(`<(?:${REFUSED.join("|")})(?:[\\t\\n\\f\\r />]|$)|attributionsrc`, "i");

/** The colours of the app that a page can use. */
export const COLOURS = ["background", "surface", "border", "text", "dim", "ok", "warning", "error", "info", "series-1", "series-2", "series-3", "series-4", "series-5", "series-6"] as const;
export type Look = { scheme: string; colours: Record<string, string> };

/** Nothing in a page can load or run. The empty `sandbox` of the frame and the policy of the app say so as well. */
const POLICY = "default-src 'none'; style-src 'unsafe-inline'; img-src data:";

/** Whether the page has something that it may not have. */
export const isWrong = (html: string): boolean => WRONG.test(html);
/** What goes into the frame, or nothing when that is wrong, or too much. */
export function readPage(html: string): CleanPage | undefined {
  try {
    return isWrong(html) ? undefined : cleanPage(html);
  } catch {
    // Asking the server again would not help.
    return undefined;
  }
}

/** The whole document for `srcdoc`, with what `readPage` gave. */
export function pageDocument(body: string, { scheme, colours }: Look): string {
  const all = COLOURS.map((name) => `--${name}:${colours[name] ?? ""}`).join(";");
  const style = `:root{color-scheme:${scheme};${all};font:14px/22px system-ui,sans-serif;color:var(--text);background:var(--background)}
*{box-sizing:border-box;scrollbar-width:thin;scrollbar-color:var(--border) transparent}
body{margin:0;padding:16px;overflow-wrap:break-word}
img,svg{max-width:100%}
input:disabled,select:disabled,textarea:disabled{opacity:1;color:var(--text)}`;
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${POLICY}"><meta name="viewport" content="width=device-width"><style>${style}</style></head>${body}</html>`;
}

/** The colours that the app has now. */
export function currentLook(): Look {
  const now = getComputedStyle(document.documentElement);
  return { scheme: now.colorScheme, colours: Object.fromEntries(COLOURS.map((name) => [name, now.getPropertyValue(`--${name}`).trim()])) };
}
