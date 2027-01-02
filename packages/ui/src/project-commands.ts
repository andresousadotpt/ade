import type { CommandTime, ProjectCommand } from "@ade/client";

// The commands of a project, without the page. docs/project-commands.md is the contract.

export const TIMES: readonly { when: CommandTime; title: string; about: string }[] = [
  { when: "button", title: "Button", about: "Runs when you click it, in a terminal of the session" },
  { when: "new_copy", title: "In each new copy", about: "Runs in a new worktree, before the agent starts" },
  { when: "settle", title: "After settling", about: "Cleans up when you settle a session with its own worktree" },
];
export const timeOf = (when: CommandTime) => TIMES.find((time) => time.when === when)!;

/** A name can be of anybody, so it stays one: “Install”, “Build” and 2 more. */
export function someNames(all: readonly { name: string }[], most = 3): string {
  const names = all.slice(0, most).map(({ name }) => `“${name.replace(/[“”„"]/g, "'")}”`);
  const more = all.length - names.length;
  if (more > 0) return `${names.join(", ")} and ${more} more`;
  return names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names.at(-1)}` : (names[0] ?? "");
}

/** What happens in a new copy before the agent starts. Nothing when the project has no such command. */
export function firstWords(commands: readonly ProjectCommand[]): { runs: string; asks: string } | undefined {
  const first = commands.filter(({ when }) => when === "new_copy");
  if (first.length === 0) return undefined;
  const waits = first.filter(({ allowed }) => !allowed);
  const runs = first.filter(({ allowed }) => allowed);
  return {
    runs: runs.length > 0 ? `Before the agent starts: ${someNames(runs)}.` : "",
    asks: waits.length > 0 ? `${someNames(waits)} ${waits.length === 1 ? "comes" : "come"} from the repository and ${waits.length === 1 ? "needs" : "need"} your yes. Without it, the agent starts and ${waits.length === 1 ? "it does" : "they do"} not run.` : "",
  };
}
