// The only bridge between the page and Electron. Keep it this small.
const electron: typeof import("electron") = require("electron");

const argument = (name: string) => process.argv.find((word) => word.startsWith(name))?.slice(name.length) ?? "";
const STATES = ["approval", "question", "value", "command", "done"];
/** As many pixels for 14 as the name says: 13, 14 or 16. */
const TEXT_SIZES = new Map<unknown, number>([["small", 13 / 14], ["normal", 1], ["large", 16 / 14]]);

electron.contextBridge.exposeInMainWorld("ade", {
  bench: process.argv.includes("--ade-bench"),
  version: argument("--ade-version="),
  connection: (): Promise<{ url: string; token: string }> => electron.ipcRenderer.invoke("ade:connection"),
  /** What this computer does, and how far the first run is. At once, because the first screen depends on it. */
  setup: (): unknown => electron.ipcRenderer.sendSync("ade:setup"),
  /** Answers when the server runs in its new role. */
  setRole: (role: string): Promise<void> => electron.ipcRenderer.invoke("ade:set-role", String(role)),
  setStep: (step: string): Promise<void> => electron.ipcRenderer.invoke("ade:set-step", String(step)),
  /** A way to another server of the group, and a pass for it. */
  server: (machine: string): Promise<{ url: string; token: string; until: number } | { refused: true }> => electron.ipcRenderer.invoke("ade:server", String(machine)),
  /** That server is not in the app any more, so the way to it closes. */
  leaveServer: (machine: string): Promise<void> => electron.ipcRenderer.invoke("ade:leave-server", String(machine)),
  /** Opens the system's folder dialog. Gives the path that the user chose, or null. */
  pickFolder: (): Promise<string | null> => electron.ipcRenderer.invoke("ade:pick-folder"),
  /** The name of the folder that a file of the user is in, and not its path. Empty when it is on no disk. */
  folderOf: (file: File): string => electron.webUtils.getPathForFile(file).split(/[\\/]/).at(-2) ?? "",
  /** Only on a Mac. False when it did not open. */
  openTailscale: (): Promise<boolean> => electron.ipcRenderer.invoke("ade:open-tailscale"),
  /** Opens an https page in the user's browser. False when the address is not allowed, or did not open. */
  openLink: (address: string): Promise<boolean> => electron.ipcRenderer.invoke("ade:open-link", address),
  /** The part of storage for the page beside this session. Without it, no page can be made. */
  pagePart: (sessionId: string): Promise<string> => electron.ipcRenderer.invoke("ade:page-part", String(sessionId)),
  /** Opens a page of this computer in the user's browser. */
  openPage: (address: string): Promise<boolean> => electron.ipcRenderer.invoke("ade:open-page", address),
  /** Runs when a page beside the chat wants to go to an address that doesn't open there. Gives a way to stop listening. */
  onPageLeaves(listener: (part: string, address: string) => void): () => void {
    const heard = (_event: unknown, part: unknown, address: unknown) => {
      if (typeof part === "string" && typeof address === "string") listener(part, address);
    };
    electron.ipcRenderer.on("ade:page-leaves", heard);
    return () => void electron.ipcRenderer.off("ade:page-leaves", heard);
  },
  /** What only an installed ADE can do. Null for one from the source code. docs/installed-app.md is the contract. */
  installed: (): Promise<unknown> => electron.ipcRenderer.invoke("ade:installed"),
  setAutostart: (on: boolean): Promise<unknown> => electron.ipcRenderer.invoke("ade:installed-do", "autostart", on === true),
  setLooking: (on: boolean): Promise<unknown> => electron.ipcRenderer.invoke("ade:installed-do", "looking", on === true),
  lookNow: (): Promise<unknown> => electron.ipcRenderer.invoke("ade:installed-do", "look"),
  /** Opens the page with the newest version in the user's browser. */
  getVersion: (): Promise<boolean> => electron.ipcRenderer.invoke("ade:get-version"),
  /** Asks first when agents work. */
  quit: (): Promise<void> => electron.ipcRenderer.invoke("ade:quit"),
  onInstalled(listener: (state: unknown) => void): void {
    electron.ipcRenderer.on("ade:installed-changed", (_event, state: unknown) => listener(state));
  },
  /** Everything gets larger or smaller together, so sizes in pixels stay right. */
  setTextSize(size: unknown): void {
    const factor = TEXT_SIZES.get(size);
    if (factor !== undefined) electron.webFrame.setZoomFactor(factor);
  },
  /** Only these three fields go on. The main process checks them again, and chooses the words. */
  notify(notice: unknown): void {
    const { sessionId, title, state } = (notice ?? {}) as Record<string, unknown>;
    if (typeof sessionId !== "string" || typeof title !== "string" || !STATES.includes(state as string)) return;
    void electron.ipcRenderer.invoke("ade:notify", { sessionId, title, state });
  },
  /** Runs when the user presses Esc while a page of an agent has the keys. This page doesn't hear of it. */
  onPageEscape(listener: () => void): void {
    electron.ipcRenderer.on("ade:page-escape", () => listener());
  },
  /** Runs when the user clicks a notification. */
  onOpenSession(listener: (sessionId: string) => void): void {
    electron.ipcRenderer.on("ade:open-session", (_event, sessionId: unknown) => {
      if (typeof sessionId === "string") listener(sessionId);
    });
  },
});
