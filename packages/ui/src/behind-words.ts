import type { Machine, SharedItem } from "@ade/client";

// What another computer hasn't heard of yet, as the page Shared settings says it. The names are from the other computers.

export type Behind = { /** Links with other permissions than that computer knows. */ links: number; lines: string[] };
type Names = {
  /** Of a computer, by its key. */
  machine: (id: string) => string;
  /** Of a setting or a setup. */
  title: (item: Pick<SharedItem, "item" | "content" | "others">) => string;
};
/** The server names at most so many. */
const MOST = 100;
const plural = (count: number, one: string, more = `${one}s`) => `${count} ${count === 1 ? one : more}`;

/** `null`: the server doesn't say it. */
export function behindOf({ id, behind, missing }: Pick<Machine, "id" | "behind" | "missing">, items: readonly SharedItem[] | undefined, names: Names): Behind | null {
  if (!behind || !missing) return null;
  const lines: string[] = [];
  const [computers, variables] = [new Set<string>(), new Set<string>()];
  let [links, other] = [0, 0];
  for (const item of behind) {
    const [kind, to, from] = item.split("/");
    // Another computer can write down one without a computer in it.
    if (kind === "access" && to && from) {
      // Only that computer enforces what leads to it.
      if (to === id) links++;
      lines.push(`What agents on ${names.machine(from)} may do on ${names.machine(to)}`);
    } else if (kind === "machine" && to) computers.add(to);
    else if (kind === "variable" && to) variables.add(to);
    else if (kind === "setting" || kind === "setup") lines.push(names.title(items?.find((one) => one.item === item) ?? { item, content: null, others: [] }));
    else other++;
  }
  for (const one of computers) lines.push(`${names.machine(one)}: its name, or whether it is in the group`);
  if (variables.size > 0) lines.push(plural(variables.size, "variable"));
  if (other > 0) lines.push(plural(other, "other change"));
  if (behind.length >= MOST && missing > behind.length) lines.push("And more. Only the first 100 are here");
  return { links, lines };
}
export const oldRulesWords = ({ links }: Behind): string => (links === 0 ? "" : `Still uses the old permissions for ${plural(links, "link")}`);
