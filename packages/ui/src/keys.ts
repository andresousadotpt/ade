export type Key = Pick<KeyboardEvent, "code" | "altKey" | "metaKey" | "ctrlKey" | "shiftKey">;
export type Command = "new" | "next" | "changes" | "terminal" | "files" | "agents" | "side" | "browser" | "find" | "everything";

/** The tools beside the chat, by the key that opens them together with Option. */
const TOOLS: Record<string, Command> = { KeyD: "changes", KeyT: "terminal", KeyF: "files", KeyA: "agents", KeyS: "side", KeyB: "browser" };

/**
 * What a key does. With Option, a Mac types letters such as "∂", so those keys count only where nobody
 * types. `typing` is true in a text field and in a terminal, and `shell` only in a terminal.
 */
export function commandFor({ code, altKey, metaKey, ctrlKey, shiftKey }: Key, mac: boolean, typing: boolean, shell = false): Command | undefined {
  const main = mac ? metaKey && !ctrlKey : ctrlKey && !metaKey;
  if (main && !altKey && !shiftKey && code === "KeyN") return "new";
  if (main && !altKey && shiftKey && code === "KeyA") return "next";
  // A shell has its own use for Ctrl+F and Ctrl+K.
  if (main && !altKey && !shiftKey && (mac || !shell)) {
    if (code === "KeyF") return "find";
    if (code === "KeyK") return "everything";
  }
  if (!altKey || metaKey || ctrlKey || shiftKey || typing) return undefined;
  return TOOLS[code];
}
