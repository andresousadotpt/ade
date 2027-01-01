import { showHidden } from "./hidden-characters.ts";

export type Link = {
  /** The only form that is shown and opened. */
  href: string;
  /** In ASCII: look-alike letters of other scripts become "xn--…". */
  host: string;
  rest: string;
  /** The host name has letters that could look like others. */
  unusual: boolean;
};

const LONGEST = 8_192;

/** Reads an address from an agent. Undefined when it must not be opened. The shell checks again. */
export function readLink(address: string): Link | undefined {
  const url = address.length <= LONGEST ? URL.parse(address) : null;
  if (!url || url.protocol !== "https:" || !url.hostname || url.username || url.password) return undefined;
  return { href: url.href, host: url.host, rest: url.href.slice(`https://${url.host}`.length), unusual: /(^|\.)xn--/.test(url.hostname) };
}

/** Splits a message into words around everything that looks like a one-time code, such as ABCD-1234. */
export function codeParts(message: string): { text: string; code: boolean }[] {
  return message.split(/(?<![\w-])([A-Z0-9]{3,8}(?:-[A-Z0-9]{3,8})+|(?=[A-Z]*\d)[A-Z0-9]{6,10})(?![\w-])/)
    .map((text, i) => ({ text, code: i % 2 === 1 })).filter(({ text }) => text !== "");
}

/** A command as one line that can't be misread: an argument with anything unusual in it gets quotes. */
export function showCommand(words: string[]): string {
  return words.map((word) => (/^[\w@%+=:,./-]+$/.test(word) ? word : `'${word.replaceAll("'", "'\\''")}'`)).join(" ");
}

/** What the user can run to give phones an https address. Undefined for an address that needs none. */
export function serveCommand(address: string, port: number): string | undefined {
  const https = /^https:\/\/[^/:]+(?::(\d+))?\/?$/.exec(address);
  return https ? `tailscale serve --bg --https=${https[1] ?? 443} http://127.0.0.1:${port}` : undefined;
}

/** A path with "~" for the home folder, and with everything invisible made visible. */
export const shortPath = (path: string): string => showHidden(path).text.replace(/^\/(?:Users|home)\/[^/]+(?=\/|$)/, "~");
