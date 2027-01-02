// The panel beside the chat: which tool each session had open, and how wide the panel is.

import { keptSetting } from "./kept-setting.ts";

export type Tool = "changes" | "terminal" | "files" | "agents" | "side" | "browser";
/** These start nothing, so they can open by themselves after a restart. */
const KEPT: readonly unknown[] = ["changes", "files", "agents"] satisfies Tool[];

const OPEN = "ade:changes-open";
const MAX_REMEMBERED = 100;
export const WIDTHS = { least: 280, normal: 472, most: 1_600 };

/** Pairs of a session and its tool. Before there were files, it was a list of sessions with open changes. */
export function readOpen(saved: string | null): Map<string, Tool> {
  const open = new Map<string, Tool>();
  try {
    const list: unknown = JSON.parse(saved ?? "[]");
    for (const item of Array.isArray(list) ? list : []) {
      const [id, tool] = Array.isArray(item) ? item : [item, "changes"];
      if (typeof id === "string" && KEPT.includes(tool)) open.set(id, tool as Tool);
    }
  } catch { /* Something else wrote there. */ }
  return open;
}

const tools = readOpen(localStorage.getItem(OPEN));
export const toolOf = (sessionId: string | undefined): Tool | undefined => (sessionId === undefined ? undefined : tools.get(sessionId));

/** Not all tools outlive the app. A shell must not start by itself. */
export function rememberTool(sessionId: string, tool: Tool | undefined): void {
  tools.delete(sessionId);
  if (tool) tools.set(sessionId, tool);
  saveTools();
}
/** Keeps nothing of sessions whose server is not in the app any more. */
export function forgetTools(isThere: (sessionId: string) => boolean): void {
  const gone = [...tools.keys()].filter((id) => !isThere(id));
  for (const id of gone) tools.delete(id);
  if (gone.length > 0) saveTools();
}
function saveTools(): void {
  const open = [...tools].filter(([, tool]) => KEPT.includes(tool));
  localStorage.setItem(OPEN, JSON.stringify(open.slice(-MAX_REMEMBERED)));
}

export const clampWidth = (width: number): number => Math.round(Math.min(WIDTHS.most, Math.max(WIDTHS.least, width)));
export const sideWidth = keptSetting<number>("ade:side-width", (saved) => clampWidth(Number(saved) || WIDTHS.normal), String);
