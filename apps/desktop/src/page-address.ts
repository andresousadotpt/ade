const LONGEST = 8_192;

/** The names that a computer has for itself. `hostname` comes from `URL`, which has already turned `0x7f.1` into `127.0.0.1`. */
export function isLoopback(hostname: string): boolean {
  const name = hostname.toLowerCase().replace(/^\[(.*)\]$/, "$1").replace(/\.$/, "");
  return name === "localhost" || name.endsWith(".localhost") || name === "::1" || name === "::" || name === "0.0.0.0" || /^127\.\d+\.\d+\.\d+$/.test(name);
}

/** May a page beside the chat be there? Only a program on the server of the session itself. */
export function mayShow(address: unknown): address is string {
  if (typeof address !== "string" || address.length > LONGEST) return false;
  const url = URL.parse(address);
  return url !== null && (url.protocol === "http:" || url.protocol === "https:") && isLoopback(url.hostname) && url.username === "" && url.password === "";
}

/** Something on the web that the user can be told about. */
export function isOutside(address: string): boolean {
  const url = address.length <= LONGEST ? URL.parse(address) : null;
  return url !== null && (url.protocol === "http:" || url.protocol === "https:") && !isLoopback(url.hostname);
}
