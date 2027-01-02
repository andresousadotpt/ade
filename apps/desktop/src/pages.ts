import { randomUUID } from "node:crypto";
import { app, session, type Session, type WebContents, type WebPreferences } from "electron";
import { isLoopback, isOutside, mayShow } from "./page-address.ts";
import { NoTunnel, openTunnel, PageProxy } from "./page-proxy.ts";
import type { Way, Ways } from "./ways.ts";

// The browser beside the chat. What is in a page comes from others, so it gets a part of Chromium of
// its own and no right that it doesn't need. docs/beside-the-chat.md is the contract.

/** A pass that ends so soon is not used any more. */
const SOON = 60_000;

/** Chromium asks nobody before it opens these. The names are its own. */
const NO_FEATURES = "FileSystemAccess,FileSystemAccessLocal";
/** Everything that a page does, but no `print()`, which opens a window of the system. */
const SANDBOX = "sandbox allow-downloads allow-forms allow-orientation-lock allow-pointer-lock allow-popups allow-popups-to-escape-sandbox allow-presentation allow-same-origin allow-scripts allow-storage-access-by-user-activation allow-top-navigation";
/** Messages for the console and titles in a second. A page with more of them would fill the memory of ADE. */
const MOST_WORDS = 10_000;
/** Electron tells the page of ADE about these, and it uses none of them. */
const UNUSED = ["console-message", "page-title-updated", "page-favicon-updated", "update-target-url", "did-change-theme-color"] as const;

/** The id of a session on another server begins with the id of its machine. */
const machineOf = (sessionId: string) => sessionId.slice(0, Math.max(0, sessionId.indexOf("~")));

export class Pages {
  #ways: Ways;
  /** The name of the part of storage for each session that showed a page. They are only in memory, and end with the app. */
  #parts = new Map<string, Promise<string>>();
  /** Also those of servers that are gone, because nothing takes a part of storage away. */
  #known = new Map<Session, string>();
  #proxies = new Map<number, { proxy: PageProxy; machine: string }>();
  #passes = new Map<string, Promise<Way>>();

  constructor(ways: Ways) {
    this.#ways = ways;
    app.on("login", (event, _contents, _details, { isProxy, host, port }, answer) => {
      const found = isProxy && host === "127.0.0.1" ? this.#proxies.get(port) : undefined;
      if (!found) return;
      event.preventDefault();
      answer(found.proxy.user, found.proxy.password);
    });
    // Otherwise Electron sends the first one that fits, and a page would know who the user is.
    app.on("select-client-certificate", (event, _contents, _url, _list, answer) => {
      event.preventDefault();
      answer();
    });
  }

  /** The page of this session may be made with this part of storage, and with no other one. */
  partOf(sessionId: unknown): Promise<string> {
    if (typeof sessionId !== "string" || sessionId.length > 200) throw new Error("not a session");
    const machine = machineOf(sessionId);
    if (machine !== "" && !/^[0-9a-f]{64}$/.test(machine)) throw new Error("not a server");
    let part = this.#parts.get(sessionId);
    if (!part) {
      part = this.#make(machine);
      this.#parts.set(sessionId, part);
      part.catch(() => this.#parts.delete(sessionId));
    }
    return part;
  }

  /** That server is not in the app any more. */
  leave(machine: string): void {
    this.#passes.delete(machine);
    for (const [port, { proxy, machine: of }] of this.#proxies) {
      if (of !== machine) continue;
      proxy.close();
      this.#proxies.delete(port);
    }
    for (const [sessionId] of this.#parts) if (machineOf(sessionId) === machine) this.#parts.delete(sessionId);
  }

  async #make(machine: string): Promise<string> {
    const name = `page-${randomUUID()}`;
    const part = session.fromPartition(name);
    restrict(part);
    if (machine !== "") {
      const proxy = new PageProxy((port) => this.#tunnel(machine, port));
      const port = await proxy.port;
      this.#proxies.set(port, { proxy, machine });
      // Without the last one, Chromium goes to this computer's own names directly.
      await part.setProxy({ mode: "fixed_servers", proxyRules: `http://127.0.0.1:${port}`, proxyBypassRules: "<-loopback>" });
    }
    this.#known.set(part, name);
    return name;
  }

  async #tunnel(machine: string, port: number) {
    try {
      return await openTunnel(await this.#pass(machine), port);
    } catch (error) {
      // The server started again, or the pass is over. Any other answer is about the port.
      if (error instanceof NoTunnel && error.status !== 401) throw error;
      this.#passes.delete(machine);
      return openTunnel(await this.#pass(machine), port);
    }
  }

  /** One pass is for all connections, because a page makes many. */
  async #pass(machine: string): Promise<Way> {
    const known = this.#passes.get(machine);
    const way = await known;
    if (way && way.until > Date.now() + SOON) return way;
    // Somebody else can have asked in between.
    const other = this.#passes.get(machine);
    if (other && other !== known) return other;
    const next = this.#ways.to(machine).then((way) => {
      if ("refused" in way) throw new NoTunnel(403);
      return way;
    });
    this.#passes.set(machine, next);
    next.catch(() => this.#passes.get(machine) === next && this.#passes.delete(machine));
    return next;
  }

  /** Changes what a page is made with, whatever was asked for. False when it must not be made. */
  allows(preferences: WebPreferences, params: Record<string, string>): boolean {
    if (![...this.#known.values()].includes(params.partition ?? "") || !mayShow(params.src)) return false;
    for (const name of Object.keys(params)) if (!["partition", "src", "instanceId"].includes(name)) delete params[name];
    for (const name of Object.keys(preferences) as (keyof WebPreferences)[]) if (name !== "partition") delete preferences[name];
    Object.assign(preferences, {
      partition: params.partition!,
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      nodeIntegrationInSubFrames: false,
      nodeIntegrationInWorker: false,
      webSecurity: true,
      allowRunningInsecureContent: false,
      webviewTag: false,
      plugins: false,
      disableDialogs: true,
      disableBlinkFeatures: NO_FEATURES,
      navigateOnDragDrop: false,
      spellcheck: false,
      enableWebSQL: false,
    } satisfies WebPreferences & { enableWebSQL: boolean });
    return true;
  }

  /** Where a page can go. `leaves` hears of addresses that don't open here. */
  watch(contents: WebContents, leaves: (partition: string, address: string) => void): void {
    const partition = this.#known.get(contents.session) ?? "";
    const outside = (address: string) => {
      if (isOutside(address)) leaves(partition, address);
    };
    contents.setWebRTCIPHandlingPolicy("disable_non_proxied_udp");
    contents.setWindowOpenHandler(({ url }) => {
      if (mayShow(url)) setImmediate(() => !contents.isDestroyed() && void contents.loadURL(url).catch(() => {}));
      else outside(url);
      return { action: "deny" };
    });
    const check = (event: { url: string; isMainFrame: boolean; preventDefault: () => void }) => {
      if (!event.isMainFrame || mayShow(event.url)) return;
      event.preventDefault();
      outside(event.url);
    };
    contents.on("will-frame-navigate", check);
    contents.on("will-redirect", check);
    // A page must not be able to hold the user by asking whether to leave.
    contents.on("will-prevent-unload", (event) => event.preventDefault());
    contents.on("will-attach-webview", (event) => event.preventDefault());
    // No event before it says that a page goes to `about:blank`, or tries `about:srcdoc`.
    let last: string | undefined;
    const back = () => {
      if (last !== undefined) void contents.loadURL(last).catch(() => {});
    };
    contents.on("did-navigate", (_event, address) => {
      if (mayShow(address)) last = address;
      else back();
    });
    contents.on("did-fail-load", (_event, _code, _words, address, isMainFrame) => {
      if (isMainFrame && address.startsWith("about:")) back();
    });
    // After this, Electron adds listeners of its own, which send each of these on.
    setImmediate(() => {
      if (contents.isDestroyed()) return;
      for (const name of UNUSED) contents.removeAllListeners(name as "console-message");
      let [words, since] = [0, 0];
      const count = () => {
        const now = Date.now();
        if (now - since > 1_000) [words, since] = [0, now];
        if (++words === MOST_WORDS) contents.forcefullyCrashRenderer();
      };
      contents.on("console-message", count);
      contents.on("page-title-updated", count);
    });
  }
}

function restrict(part: Session): void {
  part.setPermissionRequestHandler((_contents, _permission, answer) => answer(false));
  part.setPermissionCheckHandler(() => false);
  part.setDevicePermissionHandler(() => false);
  part.setDisplayMediaRequestHandler((_request, answer) => answer({}));
  part.on("will-download", (event) => event.preventDefault());
  part.setSpellCheckerEnabled(false);
  // Programs of a developer often have a certificate that nobody signed. The name leads to the server itself.
  part.setCertificateVerifyProc(({ hostname }, answer) => answer(isLoopback(hostname) ? 0 : -3));
  // Also for what no event is there for, such as going back.
  part.webRequest.onBeforeRequest(({ url, resourceType }, answer) => answer({ cancel: resourceType === "mainFrame" && !mayShow(url) }));
  part.webRequest.onHeadersReceived(({ resourceType, responseHeaders }, answer) => {
    if (resourceType !== "mainFrame" && resourceType !== "subFrame") return answer({});
    const headers = { ...responseHeaders };
    const add = (name: string, value: string) => {
      const same = Object.keys(headers).filter((other) => other.toLowerCase() === name);
      const before = same.flatMap((other) => headers[other]!);
      for (const other of same) delete headers[other];
      // Ours is the last one, which counts when both say something.
      headers[name] = [...before, value];
    };
    add("content-security-policy", SANDBOX);
    add("permissions-policy", "picture-in-picture=()");
    answer({ responseHeaders: headers });
  });
  // An ordinary browser, without the names and versions of this app.
  part.setUserAgent(part.getUserAgent().replace(/ (?!Mozilla|AppleWebKit|Chrome|Safari)[\w@/.-]+\/[\w.-]+/g, ""));
}
