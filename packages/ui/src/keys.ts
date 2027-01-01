export type Key = Pick<KeyboardEvent, "code" | "altKey" | "metaKey" | "ctrlKey" | "shiftKey">;
export type Command = "new" | "next" | "changes" | "terminal" | "files";

/** The tools beside the chat, by the key that opens them together with Option. */
const TOOLS: Record<string, Command> = { KeyD: "changes", KeyT: "terminal", KeyF: "files" };

/**
 * What a key does. With Option, a Mac types letters such as "∂", so those keys count only where nobody
 * types. `typing` is true in a text field and in a terminal.
 */
export function commandFor({ code, altKey, metaKey, ctrlKey, shiftKey }: Key, mac: boolean, typing: boolean): Command | undefined {
  const main = mac ? metaKey && !ctrlKey : ctrlKey && !metaKey;
  if (main && !altKey && !shiftKey && code === "KeyN") return "new";
  if (main && !altKey && shiftKey && code === "KeyA") return "next";
  if (!altKey || metaKey || ctrlKey || shiftKey || typing) return undefined;
  return TOOLS[code];
}
