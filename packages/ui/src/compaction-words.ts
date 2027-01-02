import type { Compaction, Row } from "@ade/client";

// What the chat says about a compaction, without the page. docs/chat.md is the contract.

const tokens = new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 });

/** Nothing unless both are known. One alone says little. */
export function sizeWords({ before, after }: Compaction): string | undefined {
  return before === undefined || after === undefined ? undefined : `${tokens.format(before)} → ${tokens.format(after)} tokens`;
}

type End = { state: "done" | "failed" | "stopped"; icon: "sync" | "alert" | "close"; words: string; why?: string };

export function endWords({ state, result, compaction }: Pick<Extract<Row, { type: "tool" }>, "state" | "result" | "compaction">): End {
  if (compaction?.stopped) return { state: "stopped", icon: "close", words: "Compacting was stopped" };
  if (state === "ok") return { state: "done", icon: "sync", words: "Context compacted" };
  // The server says "failed" when the agent gave no reason.
  return { state: "failed", icon: "alert", words: "Context could not be compacted", ...(result === "failed" || result === "" ? {} : { why: result }) };
}
