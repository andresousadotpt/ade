import type { Check, CommandRow } from "@ade/client";

// The words for the checks of a turn.

const NAMES: Record<Check["kinds"][number], string> = { tests: "Tests", types: "Type check", lint: "Lint", build: "Build", check: "Check" };

/** What is known about one command that is a check, when its end says enough. Another server sent this. */
export function judge({ check, exitCode, problem, state }: CommandRow): { title: string; failed: boolean } | undefined {
  const kinds = Array.isArray(check?.kinds) ? check.kinds.filter((kind) => Object.hasOwn(NAMES, kind)) : [];
  if (!check || kinds.length === 0 || state !== "done" || problem !== undefined || exitCode === null) return undefined;
  // The shell says with these that the program can't run, or isn't there.
  if (exitCode === 126 || exitCode === 127) return undefined;
  const failed = exitCode !== 0;
  if (failed ? check.fails !== true : check.passes !== true) return undefined;
  return { title: checkWords({ kinds, state: failed ? "failed" : "passed", exitCode, changedSince: false }).title, failed };
}

/** What the server saw, and not more: "unknown" never becomes "passed". `edited`: the turn changed files. */
export function checkWords({ kinds, state, exitCode, changedSince }: Pick<Check, "kinds" | "state" | "exitCode" | "changedSince">, edited = false): { title: string; note: string } {
  const names = kinds.map((kind, i) => (i === 0 ? NAMES[kind] : NAMES[kind].toLowerCase()));
  const last = names.length > 1 ? ` and ${names.pop()}` : "";
  const name = names.join(", ") + last;
  const title = state === "unknown" ? `${name}: result unknown` : `${name} ${state}`;
  return { title, note: [state === "failed" && exitCode !== null ? `exit ${exitCode}` : "", changedSince ? "files changed since" : edited && state === "passed" ? "after the last edit" : ""].filter(Boolean).join(", ") };
}

const ORDER: Check["state"][] = ["failed", "unknown", "passed"];
/** What needs a look comes first. */
export const sortChecks = (checks: readonly Check[]): Check[] => [...checks].sort((a, b) => ORDER.indexOf(a.state) - ORDER.indexOf(b.state));
