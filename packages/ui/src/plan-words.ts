import type { PlanEntry } from "@ade/client";

/** "Step 3 of 5: Write the migration" */
export function stepWords(entries: readonly PlanEntry[]): string {
  const working = entries.findIndex(({ status }) => status === "in_progress");
  const at = working >= 0 ? working : entries.findIndex(({ status }) => status === "pending");
  if (at < 0) return entries.length === 1 ? "The step is done" : `All ${entries.length} steps are done`;
  return `Step ${at + 1} of ${entries.length}: ${entries[at]!.text}`;
}
