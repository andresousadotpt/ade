// The addresses of the browser beside the chat. docs/beside-the-chat.md is the contract.

const LONGEST = 8_192;

/** The names that a computer has for itself. The shell looks at them again. */
function isLoopback(hostname: string): boolean {
  const name = hostname.replace(/\.$/, "");
  return name === "localhost" || name.endsWith(".localhost") || name === "[::1]" || /^127\.\d+\.\d+\.\d+$/.test(name);
}

/** `here`: a page that runs on the server of the session. `outside`: a page on the web. */
export type PageAddress = { here: string } | { outside: string };

/** Reads what the user typed, or a link. `3000` and `localhost:3000/orders` are enough. Undefined when it is no address. */
export function readPageAddress(text: string): PageAddress | undefined {
  let typed = text.trim();
  if (typed === "" || typed.length > LONGEST) return undefined;
  const port = /^:?(\d{1,5})(?=$|[/?#])/.exec(typed);
  if (port) typed = `localhost:${typed.replace(/^:/, "")}`;
  const plain = !/^[a-z][a-z\d+.-]*:\/\//i.test(typed);
  let url = URL.parse(plain ? `http://${typed}` : typed);
  if (!url || (url.protocol !== "http:" && url.protocol !== "https:") || url.hostname === "" || url.username || url.password) return undefined;
  // Programs say that they listen on all addresses, and no page is there.
  if (url.hostname === "0.0.0.0" || url.hostname === "[::]") url.hostname = "localhost";
  if (isLoopback(url.hostname)) return { here: url.href };
  // One word alone is no address of the web.
  if (plain && !url.hostname.includes(".")) return undefined;
  if (plain) url = URL.parse(`https://${typed}`) ?? url;
  return { outside: url.href };
}

/** As the field shows it: without what is always there. */
export function shortAddress(href: string): string {
  const url = URL.parse(href);
  const text = href.replace(/^http:\/\//, "");
  return url?.pathname === "/" && !url.search && !url.hash ? text.replace(/\/$/, "") : text;
}

/** Opens a page of the server beside the chat. The phone has no browser there, so nobody fills this in. */
export const pageLinks: { open?: (address: string) => void } = {};
export function pageOf(href: string): string | undefined {
  const address = pageLinks.open && /^https?:\/\//i.test(href) ? readPageAddress(href) : undefined;
  return address && "here" in address ? address.here : undefined;
}
