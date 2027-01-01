/** The path of a file inside the folder of its session, from what an agent wrote, with the line if it gave one. Undefined for a file that is somewhere else. */
export function filePath(folder: string | null | undefined, text: string): { path: string; line: number | undefined } | undefined {
  if (!folder || text === "" || text.includes("\n")) return undefined;
  const at = /(?::(\d+)(?:[:-]\d+)*|#L(\d+)\S*)$/.exec(text);
  let path = at ? text.slice(0, at.index) : text;
  const home = folder.replace(/\/+$/, "");
  if (path.startsWith("/")) {
    if (!path.startsWith(`${home}/`)) return undefined;
    path = path.slice(home.length + 1);
  }
  const parts = path.split("/").filter((part) => part !== "" && part !== ".");
  if (parts.length === 0 || parts.includes("..") || parts[0] === "~") return undefined;
  return { path: parts.join("/"), line: at ? Number(at[1] ?? at[2]) : undefined };
}
