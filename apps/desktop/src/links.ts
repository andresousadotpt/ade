const LONGEST = 8_192;

/**
 * May this address be opened in the user's browser? Never trust the page here: only https, without
 * a user name or password, and written exactly as the page showed it.
 */
export function mayOpen(address: unknown): address is string {
  if (typeof address !== "string" || address.length > LONGEST) return false;
  const url = URL.parse(address);
  return url !== null && url.protocol === "https:" && url.hostname !== "" && url.username === "" && url.password === "" && url.href === address;
}
