const { contextBridge, ipcRenderer } = require("electron")
const faults = process.argv.find((a) => a.startsWith("--faults="))
contextBridge.exposeInMainWorld("fake", {
  connection: () => ipcRenderer.invoke("connection"),
  faults: JSON.parse(faults ? faults.slice(9) : "{}"),
})
