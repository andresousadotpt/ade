import type { Check } from "@ade/client";

// The words for the checks of a turn.

const NAMES: Record<Check["kinds"][number], string> = { tests: "Tests", types: "Type check", lint: "Lint", build: "Build", check: "Check" };

/** What the server saw, and not more: "unknown" never becomes "passed". */
export function checkWords({ kinds, state, exitCode, changedSince }: Check): { title: string; note: string } {
  const names = kinds.map((kind, i) => (i === 0 ? NAMES[kind] : NAMES[kind].toLowerCase()));
  const last = names.length > 1 ? ` and ${names.pop()}` : "";
  const name = names.join(", ") + last;
  const title = state === "unknown" ? `${name}: result unknown` : `${name} ${state}`;
  return { title, note: [state === "failed" && exitCode !== null ? `exit ${exitCode}` : "", changedSince ? "files changed since" : ""].filter(Boolean).join(", ") };
}

const ORDER: Check["state"][] = ["failed", "unknown", "passed"];
/** What needs a look comes first. */
export const sortChecks = (checks: readonly Check[]): Check[] => [...checks].sort((a, b) => ORDER.indexOf(a.state) - ORDER.indexOf(b.state));
