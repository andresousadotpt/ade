import { app, BrowserWindow, dialog, ipcMain, Menu, net, Notification, powerMonitor, protocol, screen, session, shell, type IpcMainInvokeEvent } from "electron";
import { existsSync, openSync, readdirSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, extname, join, resolve, sep } from "node:path";
import { Daemon, givenEndpoint, machinePort, phoneDoor, type Endpoint } from "./daemon.ts";
import { Installed, programOf } from "./installed.ts";
import { mayOpen } from "./links.ts";
import { Notices, readNotice } from "./notices.ts";
import { mayShow } from "./page-address.ts";
import { Pages } from "./pages.ts";
import { quitWords } from "./quit-words.ts";
import { isRole, isStep, SetupFile, type Setup } from "./role.ts";
import { Ways } from "./ways.ts";

const ORIGIN = "app://ade";
const ROOT = resolve(import.meta.dirname, "../../..");
const PAGE = join(ROOT, "packages/ui/dist");
const bench = process.env.ADE_BENCH === "1";

// connect-src names this machine only. Styles need 'unsafe-inline' because xterm.js adds <style> elements.
const POLICY = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self' 'unsafe-inline'",
  // data: is for agents' icons. They are SVG, and only ever in an <img>, where they can't run or load anything.
  // blob: is for images that the page fetched from the server itself.
  "img-src 'self' data: blob:",
  "connect-src http://127.0.0.1:* ws://127.0.0.1:* http://localhost:* ws://localhost:*",
  "base-uri 'none'",
  "form-action 'none'",
  "frame-ancestors 'none'",
].join("; ");

const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".webp": "image/webp",
  ".css": "text/css; charset=utf-8",
};

if (process.env.ADE_USER_DATA) app.setPath("userData", resolve(process.env.ADE_USER_DATA));
// Two servers must not use the same data. The one that runs already shows its window.
if (!app.requestSingleInstanceLock()) process.exit(0);

protocol.registerSchemesAsPrivileged([
  // codeCache keeps compiled scripts between starts.
  { scheme: "app", privileges: { standard: true, secure: true, supportFetchAPI: true, codeCache: true } },
]);

let daemon: Daemon | undefined;
/** What this computer does. Undefined when someone else started the server. */
let setup: SetupFile | undefined;
let endpoint: () => Promise<Endpoint>;
const given = givenEndpoint(process.env);
if (given) {
  endpoint = async () => given;
} else {
  const program = process.env.ADE_DAEMON ?? programOf(ROOT, app.isPackaged ? process.resourcesPath : undefined);
  // A newer version can come while this one runs. Through an open file, a restart of the server still gets the old one.
  const kept = process.platform === "linux" && app.isPackaged && existsSync(program) ? `/proc/${process.pid}/fd/${openSync(program, "r")}` : undefined;
  const servers = process.env.ADE_SERVERS ? resolve(process.env.ADE_SERVERS) : join(dirname(program), "servers");
  const data = process.env.ADE_DATA ?? join(app.getPath("userData"), "server");
  setup = new SetupFile(join(app.getPath("userData"), "computer.json"), data);
  daemon = new Daemon({
    program,
    kept,
    data,
    client: setup.now().role !== "server",
    agents: process.env.ADE_AGENTS ? resolve(process.env.ADE_AGENTS) : undefined,
    worktrees: resolve(process.env.ADE_WORKTREES || join(homedir(), "ade/worktrees")),
    phones: phoneDoor(process.env, join(ROOT, "packages/ui/phone/dist")),
    servers: existsSync(servers) ? servers : undefined,
    machinePort: machinePort(process.env),
    codeTest: process.env.ADE_CODE_TEST,
    marketTest: process.env.ADE_MARKET_TEST,
    diskTest: process.env.ADE_DISK_TEST,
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

/** The first screen depends on this, so the page waits for it. It is in memory here. */
ipcMain.on("ade:setup", (event) => {
  event.returnValue = (setup ? { ...setup.now(), fixed: false } : { role: "server", step: "done", fixed: true }) satisfies Setup & { fixed: boolean };
});
/** Answers when the server runs in its new role. */
ipcMain.handle("ade:set-role", async (event, role: unknown): Promise<void> => {
  checkSender(event);
  if (!setup || !daemon || !isRole(role)) throw new Error("refused");
  setup.setRole(role);
  try {
    // Nothing runs in the background on a computer that only controls others.
    if (role === "client" && installed?.startsWithComputer()) installed.setAutostart(false);
  } finally {
    // Also when that file can't be deleted, because the role is saved already.
    await daemon.setClient(role === "client");
  }
});
ipcMain.handle("ade:set-step", (event, step: unknown): void => {
  checkSender(event);
  if (!setup || !isStep(step)) throw new Error("refused");
  setup.setStep(step);
});

/** Undefined for an ADE from the source code. docs/installed-app.md is the contract. */
const installed = app.isPackaged ? new Installed({
  version: app.getVersion(),
  app: ROOT,
  // Nobody tried it on a Mac yet.
  program: process.platform === "linux" ? process.execPath : undefined,
  env: process.env,
  home: homedir(),
  file: join(app.getPath("userData"), "installed.json"),
  fetch: (address, options) => net.fetch(address, options),
  changed: (state) => BrowserWindow.getAllWindows().forEach((window) => window.webContents.send("ade:installed-changed", state)),
}) : undefined;
ipcMain.handle("ade:installed", (event) => {
  checkSender(event);
  return installed?.now() ?? null;
});
/** The page names what to do, and no address and no file. */
ipcMain.handle("ade:installed-do", async (event, what: unknown, on: unknown) => {
  checkSender(event);
  if (!installed) throw new Error("refused");
  if (what === "autostart") installed.setAutostart(on === true);
  else if (what === "looking") installed.setLooking(on === true);
  else if (what === "look") await installed.look();
  else throw new Error("refused");
  return installed.now();
});
ipcMain.handle("ade:get-version", async (event): Promise<boolean> => {
  checkSender(event);
  const page = installed?.page();
  return page !== undefined && shell.openExternal(page).then(() => true, () => false);
});
ipcMain.handle("ade:quit", (event): void => {
  checkSender(event);
  app.quit();
});

const ways = new Ways(() => endpoint());
/** The page may only connect to this computer, so it gets a port here that leads to the other server. */
ipcMain.handle("ade:server", (event, machine: unknown) => {
  checkSender(event);
  return ways.to(machine);
});
ipcMain.handle("ade:leave-server", (event, machine: unknown) => {
  checkSender(event);
  ways.close(String(machine));
  pages.leave(String(machine));
});

const pages = new Pages(ways);
/** Gives the part of storage that the page beside this session is made with. */
ipcMain.handle("ade:page-part", (event, sessionId: unknown): Promise<string> => {
  checkSender(event);
  return pages.partOf(sessionId);
});
/** The same page in the user's browser. Only for a session on this computer, which the page of ADE takes care of. */
ipcMain.handle("ade:open-page", async (event, address: unknown): Promise<boolean> => {
  checkSender(event);
  return mayShow(address) && shell.openExternal(address).then(() => true, () => false);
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

/** The page can't name another program. */
ipcMain.handle("ade:open-tailscale", async (event): Promise<boolean> => {
  checkSender(event);
  return process.platform === "darwin" && await shell.openPath("/Applications/Tailscale.app") === "";
});

/** Without this, a notification could be thrown away before it is clicked. */
const onScreen = new Set<Notification>();
const notices = new Notices(({ title, body, sessionId }) => {
  const notification = new Notification({ title, body });
  onScreen.add(notification);
  notification.once("close", () => onScreen.delete(notification));
  notification.once("click", () => {
    onScreen.delete(notification);
    const window = showWindow();
    if (sessionId !== undefined) window?.webContents.send("ade:open-session", sessionId);
  });
  notification.show();
}, () => BrowserWindow.getFocusedWindow() !== null);

/** The page knows the sessions, and the user's choice. What may be shown is decided here. */
ipcMain.handle("ade:notify", (event, value: unknown): void => {
  checkSender(event);
  if (bench || !Notification.isSupported()) return;
  const notice = readNotice(value);
  if (notice) notices.add(notice);
});

app.on("web-contents-created", (_event, contents) => {
  if (contents.getType() === "webview") {
    return pages.watch(contents, (part, address) => contents.hostWebContents?.send("ade:page-leaves", part, address));
  }
  contents.setWindowOpenHandler(() => ({ action: "deny" }));
  contents.on("will-navigate", (event) => event.preventDefault());
  // Also for the frame of a page of an agent, where a link could open something. docs/pages.md is the contract.
  contents.on("will-frame-navigate", (event) => {
    if (!event.isMainFrame && event.url !== "about:srcdoc") event.preventDefault();
  });
  contents.on("before-input-event", (_event, { type, key }) => {
    if (type === "keyDown" && key === "Escape" && contents.focusedFrame !== contents.mainFrame) contents.send("ade:page-escape");
  });
  contents.on("will-redirect", (event) => event.preventDefault());
  contents.on("will-attach-webview", (event, preferences, params) => {
    if (!contents.getURL().startsWith(`${ORIGIN}/`) || !pages.allows(preferences, params)) event.preventDefault();
  });
});

/** An installed ADE keeps its page in memory, because a newer version can take the files away while this one runs. */
const keptFiles = new Map(app.isPackaged && existsSync(PAGE) ? readdirSync(PAGE, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile()).map((entry) => {
  const file = join(entry.parentPath, entry.name);
  const content = readFile(file);
  content.catch(() => {});
  return [file, content] as const;
}) : []);

async function serve(request: Request): Promise<Response> {
  const url = new URL(request.url);
  const file = resolve(PAGE, `.${url.pathname === "/" ? "/index.html" : decodeURIComponent(url.pathname)}`);
  const type = TYPES[extname(file)];
  if (url.host !== "ade" || request.method !== "GET" || !file.startsWith(PAGE + sep) || !type) return new Response(null, { status: 404 });
  try {
    return new Response(await (keptFiles.get(file) ?? readFile(file)), {
      headers: { "Content-Type": type, "Content-Security-Policy": POLICY, "X-Content-Type-Options": "nosniff" },
    });
  } catch {
    return new Response(null, { status: 404 });
  }
}

/**
 * Tests must not disturb whoever works on this computer. "hidden" shows no window at all. "second" is
 * for measuring, which needs a real one: on another display than the main one, if there is one.
 */
const quiet = process.env.ADE_WINDOW === "hidden" || process.env.ADE_WINDOW === "second" ? process.env.ADE_WINDOW : undefined;
// No icon in the Dock, and the keyboard stays with the app that has it.
if (quiet && process.platform === "darwin") app.setActivationPolicy("accessory");

/** The window that is there, in front of the others. Nothing when it has to be opened first. */
function showWindow(): BrowserWindow | undefined {
  const [window] = BrowserWindow.getAllWindows();
  if (!window) return void openWindow();
  if (window.isMinimized()) window.restore();
  window.show();
  window.focus();
  return window;
}

/** `unseen`: the page knows what to notify the user about, so it runs also when nobody wants to see it. */
function openWindow(unseen = false): void {
  const main = screen.getPrimaryDisplay().id;
  const other = quiet === "second" ? screen.getAllDisplays().find(({ id }) => id !== main)?.workArea : undefined;
  const window = new BrowserWindow({
    width: 1440,
    height: 900,
    show: !quiet && !unseen,
    ...(other && { x: other.x, y: other.y }),
    minWidth: 800,
    minHeight: 500,
    backgroundColor: "#0d0d0d",
    titleBarStyle: process.platform === "linux" ? "hidden" : "hiddenInset",
    trafficLightPosition: { x: 14, y: 12 },
    // Linux has no buttons of its own in such a window. They are as high as the empty strip at the top of the page.
    ...(process.platform === "linux" && { titleBarOverlay: { color: "#0d0d0d", symbolColor: "#a3a3a3", height: 36 } }),
    webPreferences: {
      preload: join(import.meta.dirname, "preload.cjs"),
      contextIsolation: true,
      sandbox: true,
      nodeIntegration: false,
      // For the browser beside the chat. `will-attach-webview` decides what may be made.
      webviewTag: true,
      spellcheck: false,
      // Chromium stops drawing a window that nobody can see.
      backgroundThrottling: quiet !== "hidden",
      additionalArguments: [`--ade-version=${app.getVersion()}`, ...(bench ? ["--ade-bench"] : [])],
    },
  });
  if (quiet === "second") window.showInactive();
  window.on("close", (event) => {
    // Schedules would stop until the next login.
    if (quitting || !installed?.startsWithComputer()) return;
    event.preventDefault();
    window.hide();
  });
  void window.loadURL(`${ORIGIN}/`);
}

/** The computer starts ADE with it, when nobody asked for a window. */
const BACKGROUND = "--background";
let startsAgain = false;
app.on("second-instance", (_event, words) => {
  if (quitting) {
    // That one has ended already, so this one starts the next when it is done.
    if (!startsAgain) app.relaunch({ args: words.includes(BACKGROUND) ? [BACKGROUND] : [] });
    return void (startsAgain = true);
  }
  if (app.isReady() && !words.includes(BACKGROUND)) showWindow();
});

void app.whenReady().then(() => {
  protocol.handle("app", serve);
  // Copying an image after a click is the only thing that the page may ask for.
  const mayUse = (permission: string, from: string) => permission === "clipboard-sanitized-write" && from === `${ORIGIN}/`;
  session.defaultSession.setPermissionRequestHandler((_contents, permission, answer, { requestingUrl, isMainFrame }) => answer(isMainFrame && mayUse(permission, requestingUrl)));
  session.defaultSession.setPermissionCheckHandler((_contents, permission, origin) => mayUse(permission, origin));
  // The default menu can reload the page and open developer tools. Only the measuring script needs those.
  if (process.platform === "darwin") {
    Menu.setApplicationMenu(Menu.buildFromTemplate([{ role: "appMenu" }, { role: "editMenu" }, { role: "windowMenu" }]));
  } else {
    Menu.setApplicationMenu(null);
  }
  // Not before, because Electron sets its own, and the last one counts.
  endOnSignals();
  // The computer shuts down, and waits for no answer.
  powerMonitor.on("shutdown", () => void (mayQuit = true));
  openWindow(installed !== undefined && process.argv.includes(BACKGROUND));
  installed?.start();
  app.on("browser-window-focus", () => installed?.tell());
  app.on("activate", () => {
    if (BrowserWindow.getAllWindows().length === 0) openWindow();
  });
});

app.on("window-all-closed", () => {
  if (process.platform !== "darwin" || bench) app.quit();
});

/** The user said yes, nobody is there to ask, or nothing works. */
let mayQuit = (!!quiet || bench) && process.env.ADE_ASK_TO_QUIT !== "1";
let asking = false;
/** The windows close because ADE ends. */
let quitting = false;
app.on("before-quit", (event) => {
  if (mayQuit || !daemon) return void (quitting = true);
  event.preventDefault();
  if (asking) return;
  asking = true;
  void askToQuit(daemon).catch(() => true).then((quit) => {
    asking = false;
    if (quit) {
      mayQuit = true;
      app.quit();
    } else if (BrowserWindow.getAllWindows().length === 0) {
      // Closing the last window was how the user wanted to quit.
      openWindow();
    }
  });
});

async function askToQuit(daemon: Daemon): Promise<boolean> {
  const now = await daemon.working();
  // The signal to end can come while the server answers.
  if (!now || now.working === 0 || mayQuit) return true;
  const { response } = await dialog.showMessageBox({ type: "question", ...quitWords(now), buttons: ["Quit ADE", "Cancel"], defaultId: 0, cancelId: 1 });
  return response === 0;
}

let stopped = false;
app.on("will-quit", (event) => {
  if (stopped || !daemon) return;
  event.preventDefault();
  void daemon.stop().finally(() => {
    stopped = true;
    app.quit();
  });
});
/** Somebody ends the app from outside, such as the system when the user logs out. */
function endOnSignals(): void {
  const end = () => {
    mayQuit = true;
    app.quit();
  };
  // The signal can come more than once.
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) process.on(signal, end);
}
