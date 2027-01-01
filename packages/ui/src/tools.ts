// The panel beside the chat: which tool each session had open, and how wide the panel is.

export type Tool = "changes" | "terminal";

const OPEN = "ade:changes-open";
const WIDTH = "ade:side-width";
const MAX_REMEMBERED = 100;
export const WIDTHS = { least: 280, normal: 472, most: 1_600 };

function readOpen(): Map<string, Tool> {
  try {
    const ids: unknown = JSON.parse(localStorage.getItem(OPEN) ?? "[]");
    if (Array.isArray(ids)) return new Map(ids.filter((id) => typeof id === "string").map((id) => [id, "changes"]));
  } catch { /* Something else wrote there. */ }
  return new Map();
}

const tools = readOpen();
export const toolOf = (sessionId: string | undefined): Tool | undefined => (sessionId === undefined ? undefined : tools.get(sessionId));

/** Only open changes outlive the app. A shell must not start by itself. */
export function rememberTool(sessionId: string, tool: Tool | undefined): void {
  tools.delete(sessionId);
  if (tool) tools.set(sessionId, tool);
  const open = [...tools].filter(([, tool]) => tool === "changes").map(([id]) => id);
  localStorage.setItem(OPEN, JSON.stringify(open.slice(-MAX_REMEMBERED)));
}

export const clampWidth = (width: number): number => Math.round(Math.min(WIDTHS.most, Math.max(WIDTHS.least, width)));
export const savedWidth = (): number => clampWidth(Number(localStorage.getItem(WIDTH)) || WIDTHS.normal);
export const saveWidth = (width: number): void => localStorage.setItem(WIDTH, String(width));
