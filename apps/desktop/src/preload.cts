// The only bridge between the page and Electron. Keep it this small.
const electron: typeof import("electron") = require("electron");

electron.contextBridge.exposeInMainWorld("ade", {
  bench: process.argv.includes("--ade-bench"),
  connection: (): Promise<{ url: string; token: string }> => electron.ipcRenderer.invoke("ade:connection"),
});
