// A small stand-in for the desktop app. FAKE_FAULTS (JSON) adds known problems; see page.js.
const { app, BrowserWindow, protocol } = require("electron")
const { spawn } = require("node:child_process")
const { readFileSync } = require("node:fs")
const { join } = require("node:path")

const faults = JSON.parse(process.env.FAKE_FAULTS ?? "{}")
if (process.env.ADE_USER_DATA) app.setPath("userData", process.env.ADE_USER_DATA)
protocol.registerSchemesAsPrivileged([{ scheme: "app", privileges: { standard: true, secure: true, supportFetchAPI: true } }])

async function server() {
  if (process.env.ADE_URL) return { url: process.env.ADE_URL, token: process.env.ADE_TOKEN }
  const program = process.env.ADE_DAEMON
  const child = spawn(program, ["--port", "0", "--data", process.env.ADE_DATA], { stdio: ["ignore", "pipe", "inherit"] })
  app.on("quit", () => child.kill())
  return new Promise((done) => child.stdout.once("data", (d) => {
    const { port, token } = JSON.parse(d.toString().split("\n")[0])
    done({ url: `http://127.0.0.1:${port}`, token: token ?? process.env.ADE_TOKEN })
  }))
}
app.whenReady().then(async () => {
  if (faults.startDelayMs) await new Promise((r) => setTimeout(r, faults.startDelayMs))
  protocol.handle("app", (req) => {
    const name = new URL(req.url).pathname.slice(1) || "index.html"
    if (!["index.html", "page.js"].includes(name)) return new Response("", { status: 404 })
    return new Response(readFileSync(join(__dirname, name)), { headers: { "content-type": name.endsWith("js") ? "text/javascript" : "text/html; charset=utf-8" } })
  })
  const offscreen = process.env.FAKE_OFFSCREEN === "1"
  const { ipcMain } = require("electron")
  const connection = server()
  ipcMain.handle("connection", () => connection)
  const win = new BrowserWindow({ width: 1200, height: 800, webPreferences: { preload: join(__dirname, "preload.cjs"), offscreen, additionalArguments: [`--faults=${JSON.stringify(faults)}`], backgroundThrottling: process.env.FAKE_UNTHROTTLED !== "1" } })
  if (offscreen) win.webContents.setFrameRate(60)
  win.loadURL("app://ade/")
})
app.on("window-all-closed", () => app.quit())
