import { app, BrowserWindow, dialog, ipcMain, Menu, protocol, session, shell, type IpcMainInvokeEvent } from "electron";
import { existsSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { extname, join, resolve, sep } from "node:path";
import { Daemon, givenEndpoint, phoneDoor, type Endpoint } from "./daemon.ts";
import { mayOpen } from "./links.ts";

const ORIGIN = "app://ade";
const ROOT = resolve(import.meta.dirname, "../../..");
const PAGE = join(ROOT, "packages/ui/dist");
const bench = process.env.ADE_BENCH === "1";

// connect-src names this machine only. Styles need 'unsafe-inline' because xterm.js adds <style> elements.
const POLICY = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self' 'unsafe-inline'",
  // Agents' icons. They are SVG, and only ever in an <img>, where they can't run or load anything.
  "img-src data:",
  "connect-src http://127.0.0.1:* ws://127.0.0.1:* http://localhost:* ws://localhost:*",
  "base-uri 'none'",
  "form-action 'none'",
  "frame-ancestors 'none'",
].join("; ");

const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
};

if (process.env.ADE_USER_DATA) app.setPath("userData", resolve(process.env.ADE_USER_DATA));

protocol.registerSchemesAsPrivileged([
  // codeCache keeps compiled scripts between starts.
  { scheme: "app", privileges: { standard: true, secure: true, supportFetchAPI: true, codeCache: true } },
]);

let daemon: Daemon | undefined;
let endpoint: () => Promise<Endpoint>;
const given = givenEndpoint(process.env);
if (given) {
  endpoint = async () => given;
} else {
  const built = ["release", "debug"].map((kind) => join(ROOT, "target", kind, "ade-daemon")).find(existsSync);
  daemon = new Daemon({
    program: process.env.ADE_DAEMON ?? built ?? join(ROOT, "target/release/ade-daemon"),
    data: process.env.ADE_DATA ?? join(app.getPath("userData"), "server"),
    agents: process.env.ADE_AGENTS ? resolve(process.env.ADE_AGENTS) : undefined,
    worktrees: resolve(process.env.ADE_WORKTREES || join(homedir(), "ade/worktrees")),
    phones: phoneDoor(process.env, join(ROOT, "packages/ui/phone/dist")),
    bench,
  });
  endpoint = () => daemon!.endpoint();
}

/** Only our own page may ask, and not a frame inside it. */
function checkSender({ senderFrame }: IpcMainInvokeEvent): void {
  if (senderFrame?.origin !== ORIGIN || senderFrame.parent) throw new Error("refused");
}

ipcMain.handle("ade:connection", (event) => {
  checkSender(event);
  return endpoint();
});

let picking = false;
/** Opens the system's folder dialog. The page gets the path that the user chose, and nothing else. */
ipcMain.handle("ade:pick-folder", async (event): Promise<string | null> => {
  checkSender(event);
  const window = BrowserWindow.fromWebContents(event.sender);
  if (!window || picking) return null;
  picking = true;
  try {
    const { canceled, filePaths } = await dialog.showOpenDialog(window, { properties: ["openDirectory", "createDirectory"] });
    return canceled ? null : (filePaths[0] ?? null);
  } finally {
    picking = false;
  }
});

ipcMain.handle("ade:open-link", async (event, address: unknown): Promise<boolean> => {
  checkSender(event);
  if (!mayOpen(address)) return false;
  // The error is not logged, because it can hold the address.
  return shell.openExternal(address).then(() => true, () => false);
});

app.on("web-contents-created", (_event, contents) => {
  contents.setWindowOpenHandler(() => ({ action: "deny" }));
  contents.on("will-navigate", (event) => event.preventDefault());
  contents.on("will-redirect", (event) => event.preventDefault());
  contents.on("will-attach-webview", (event) => event.preventDefault());
});

async function serve(request: Request): Promise<Response> {
  const url = new URL(request.url);
  const file = resolve(PAGE, `.${url.pathname === "/" ? "/index.html" : decodeURIComponent(url.pathname)}`);
  const type = TYPES[extname(file)];
  if (url.host !== "ade" || request.method !== "GET" || !file.startsWith(PAGE + sep) || !type) return new Response(null, { status: 404 });
  try {
    return new Response(await readFile(file), {
      headers: { "Content-Type": type, "Content-Security-Policy": POLICY, "X-Content-Type-Options": "nosniff" },
    });
  } catch {
    return new Response(null, { status: 404 });
  }
}

function openWindow(): void {
  const window = new BrowserWindow({
    width: 1440,
    height: 900,
    minWidth: 800,
    minHeight: 500,
    backgroundColor: "#0d0d0d",
    titleBarStyle: "hiddenInset",
    trafficLightPosition: { x: 14, y: 12 },
    webPreferences: {
      preload: join(import.meta.dirname, "preload.cjs"),
      contextIsolation: true,
      sandbox: true,
      nodeIntegration: false,
      webviewTag: false,
      spellcheck: false,
      additionalArguments: bench ? ["--ade-bench"] : [],
    },
  });
  void window.loadURL(`${ORIGIN}/`);
}

void app.whenReady().then(() => {
  protocol.handle("app", serve);
  session.defaultSession.setPermissionRequestHandler((_contents, _permission, answer) => answer(false));
  session.defaultSession.setPermissionCheckHandler(() => false);
  // The default menu can reload the page and open developer tools. Only the measuring script needs those.
  if (process.platform === "darwin") {
    Menu.setApplicationMenu(Menu.buildFromTemplate([{ role: "appMenu" }, { role: "editMenu" }, { role: "windowMenu" }]));
  } else {
    Menu.setApplicationMenu(null);
  }
  openWindow();
  app.on("activate", () => {
    if (BrowserWindow.getAllWindows().length === 0) openWindow();
  });
});

app.on("window-all-closed", () => {
  if (process.platform !== "darwin" || bench) app.quit();
});

let stopped = false;
app.on("will-quit", (event) => {
  if (stopped || !daemon) return;
  event.preventDefault();
  void daemon.stop().finally(() => {
    stopped = true;
    app.quit();
  });
});
for (const signal of ["SIGINT", "SIGTERM"] as const) process.on(signal, () => app.quit());
