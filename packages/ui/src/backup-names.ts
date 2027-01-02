import { keyWords } from "./server-words.ts";

/** How many servers a sentence names, so that made-up ones can't fill the page. */
export const FEW = 5;
export const few = (names: string[]): string[] => (names.length > FEW ? [...names.slice(0, FEW), `${names.length - FEW} more`] : names);

/**
 * Each server chose its name. So one that two of them have comes with the start of the key, and one with letters that can
 * look like others.
 */
export function nameWithKey(id: string, name: string, servers: { id: string | undefined; name: string }[]): string {
  const isUsed = servers.some((other) => other.id !== id && other.name === name);
  return isUsed || /[^\x20-\x7e]/.test(name) ? `${name} (${keyWords(id)})` : name;
}

/** Whose logo the repository has. Only the two sites themselves: another name can be anybody's. */
export function codeHostOf(url: string): "github" | "gitlab" | undefined {
  const host = /^(?:(?:https|ssh|git):\/\/(?:[^@/]*@)?|[^@/:]+@)([^/:@]+)[:/]/.exec(url)?.[1]?.toLowerCase();
  return host === "github.com" ? "github" : host === "gitlab.com" ? "gitlab" : undefined;
}
