// The only bridge between the page and Electron. Keep it this small.
const electron: typeof import("electron") = require("electron");

electron.contextBridge.exposeInMainWorld("ade", {
  bench: process.argv.includes("--ade-bench"),
  connection: (): Promise<{ url: string; token: string }> => electron.ipcRenderer.invoke("ade:connection"),
  /** Opens the system's folder dialog. Gives the path that the user chose, or null. */
  pickFolder: (): Promise<string | null> => electron.ipcRenderer.invoke("ade:pick-folder"),
  /** Opens an https page in the user's browser. False when the address is not allowed, or did not open. */
  openLink: (address: string): Promise<boolean> => electron.ipcRenderer.invoke("ade:open-link", address),
});
