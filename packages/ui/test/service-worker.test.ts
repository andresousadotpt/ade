import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";

// `phone/sw.js` is no module, so it runs here with a pretend browser around it.
const source = readFileSync(join(import.meta.dirname, "../phone/sw.js"), "utf8");
const HERE = "https://computer.example.ts.net";

function worker({ version = "two", kept = {}, pages = [] as { focus: () => Promise<void>; postMessage: (data: unknown) => void }[] }: { version?: string; kept?: Record<string, string[]>; pages?: { focus: () => Promise<void>; postMessage: (data: unknown) => void }[] } = {}) {
  const stores = new Map(Object.entries(kept).map(([name, paths]) => [name, new Map(paths.map((path) => [path, `${name}:${path}`]))]));
  const caches = {
    open: async (name: string) => {
      const store = stores.get(name) ?? new Map<string, string>();
      stores.set(name, store);
      return {
        addAll: async (requests: { url: string; cache: string }[]) => { for (const { url, cache } of requests) store.set(url, `${cache}:${url}`); },
        match: async (path: string) => store.get(path),
      };
    },
    keys: async () => [...stores.keys()],
    delete: async (name: string) => stores.delete(name),
  };
  const shown: [title: string, options: Record<string, unknown>][] = [];
  const opened: string[] = [];
  const handlers = new Map<string, (event: any) => void>();
  const self = {
    location: { origin: HERE },
    addEventListener: (name: string, run: (event: any) => void) => handlers.set(name, run),
    skipWaiting: vi.fn(),
    clients: { claim: vi.fn(async () => {}), matchAll: async () => pages, openWindow: async (url: string) => void opened.push(url) },
    registration: { showNotification: async (title: string, options: Record<string, unknown>) => void shown.push([title, options]) },
  };
  const fetched = vi.fn(async (request: { url: string }) => `network:${request.url}`);
  class Request { url: string; cache: string; constructor(url: string, { cache }: { cache: string }) { this.url = url; this.cache = cache; } }
  const text = source.replace("__VERSION__", version).replace('"__FILES__"', JSON.stringify(JSON.stringify(["/index.html", "/app.js"])));
  new Function("self", "caches", "fetch", "Request", text)(self, caches, fetched, Request);
  /** Gives what the browser would wait for. */
  const send = async (name: string, event: object = {}): Promise<unknown> => {
    let result: unknown;
    const keep = (promise: unknown) => void (result = promise);
    handlers.get(name)!({ waitUntil: keep, respondWith: keep, ...event });
    return result;
  };
  const get = (url: string, method = "GET") => send("fetch", { request: { url: url.startsWith("/") ? HERE + url : url, method } });
  return { send, get, stores, shown, opened, self, fetched };
}

describe("the service worker", () => {
  it("keeps the files of the app, past the browser's cache, and nothing else", async () => {
    const { send, get, stores } = worker();
    await send("install");
    expect([...stores.get("ade-app-two")!]).toEqual([["/index.html", "reload:/index.html"], ["/app.js", "reload:/app.js"]]);
    expect(await get("/")).toBe("reload:/index.html");
    expect(await get("/app.js")).toBe("reload:/app.js");
  });

  it("lets every other request go to the server by itself", async () => {
    const { send, get, fetched } = worker();
    await send("install");
    for (const path of ["/sessions", "/me", "/shared", "/far/abc/sessions/s1/rows", "/images/1", "/far/app.js", "https://other.example/app.js"]) expect(await get(path), path).toBeUndefined();
    expect(await get("/app.js", "POST")).toBeUndefined();
    expect(fetched).not.toHaveBeenCalled();
  });

  it("asks the server for a file that the browser threw away", async () => {
    const { get } = worker();
    expect(await get("/app.js")).toBe(`network:${HERE}/app.js`);
  });

  it("waits with a new version until the page says so, and then throws only its own old files away", async () => {
    const { send, stores, self } = worker({ kept: { "ade-app-one": ["/app.js"], other: ["/x"] } });
    await send("install");
    expect(self.skipWaiting).not.toHaveBeenCalled();
    await send("message", { data: "something" });
    expect(self.skipWaiting).not.toHaveBeenCalled();
    await send("message", { data: "take-over" });
    expect(self.skipWaiting).toHaveBeenCalledOnce();
    await send("activate");
    expect([...stores.keys()]).toEqual(["other", "ade-app-two"]);
  });

  it("shows what the server says, one for each session", async () => {
    const { send, shown } = worker();
    await send("push", { data: { json: () => ({ title: "acme-api on hetzner-1", body: "Claude Code needs your approval", server: "h1", session: "s1", tag: "h1~s1" }) } });
    expect(shown[0]).toEqual(["acme-api on hetzner-1", expect.objectContaining({ body: "Claude Code needs your approval", tag: "h1~s1", data: { server: "h1", session: "s1" } })]);
  });

  it("shows something for a message that it can't read, because a browser wants that", async () => {
    const { send, shown } = worker();
    await send("push", { data: null });
    await send("push", { data: { json: () => ({ title: 5, body: { a: 1 }, session: ["x"] }) } });
    expect(shown.map(([title, { body, data }]) => [title, body, data])).toEqual(Array(2).fill(["ADE", "Something changed in a session", { session: "", server: "" }]));
  });

  it("opens the session in the app that is open, or opens the app", async () => {
    const page = { focus: vi.fn(async () => {}), postMessage: vi.fn() };
    const touch = (server: string, session: string) => ({ notification: { close: vi.fn(), data: { server, session } } });
    const one = worker({ pages: [page] });
    await one.send("notificationclick", touch("h1", "s1"));
    expect(page.focus).toHaveBeenCalledOnce();
    expect(page.postMessage).toHaveBeenCalledWith({ open: "h1~s1" });
    expect(one.opened).toEqual([]);

    const none = worker();
    await none.send("notificationclick", touch("", "s 1&x"));
    await none.send("notificationclick", touch("", ""));
    expect(none.opened).toEqual(["/#open=s%201%26x", "/"]);
  });
});
