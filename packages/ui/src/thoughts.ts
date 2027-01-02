import type { SmallSteps } from "@ade/client";
import { count, duration } from "./folds.ts";
import { keptSetting } from "./kept-setting.ts";

// What the chat says about the thoughts of an agent, without the page. docs/chat.md is the contract.

/** Whether the lines with them begin open. */
export const THOUGHTS = ["closed", "open"] as const;
export const thoughts = keptSetting<(typeof THOUGHTS)[number]>("ade:thoughts", (saved) => (saved === "open" ? "open" : "closed"), (how) => how);

export function thoughtWords(runs: boolean, ms: number | undefined): string {
  return runs ? "Thinking" : ms === undefined || ms < 500 ? "Thought" : `Thought for ${duration(ms)}`;
}

/** The line that stands for small steps. A thought is no tool call. */
export function smallWords({ start, end, thoughts = 0 }: SmallSteps): string {
  const calls = end - start + 1 - thoughts;
  return calls > 0 ? count(calls, "tool call") : count(thoughts, "thought");
}
