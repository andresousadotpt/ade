import { beforeEach, describe, expect, it, vi } from "vitest";

// The phone app with a pretend browser around it. It tries links and leftovers that the security review found.

class Store {
  [name: string]: unknown;
  getItem(name: string) { return Object.hasOwn(this, name) ? String(this[name]) : null; }
  setItem(name: string, value: string) { this[name] = String(value); }
  removeItem(name: string) { delete this[name]; }
}

let storage: Store;
function browser(hash: string, name: string | undefined) {
  storage = new Store();
  if (name !== undefined) storage.setItem("ade:phone", name);
  const target = () => ({ addEventListener: () => {}, removeEventListener: () => {} });
  const style = { setProperty: () => {} };
  const document = { ...target(), visibilityState: "visible", documentElement: { style, classList: { toggle: () => {} } }, querySelectorAll: () => [], fonts: { ...target(), ready: Promise.resolve() } };
  const replaced: unknown[][] = [];
  const globals = {
    document, localStorage: storage, indexedDB: { open: () => ({}) },
    location: { origin: "https://computer.example.ts.net", hostname: "computer.example.ts.net", host: "computer.example.ts.net", hash },
    history: { state: null, replaceState: (...all: unknown[]) => void replaced.push(all), pushState: (...all: unknown[]) => void replaced.push(all), back: () => {} },
    navigator: { userAgent: "test" }, matchMedia: () => ({ matches: false, ...target() }),
    visualViewport: { height: 800, offsetTop: 0, ...target() }, getComputedStyle: () => ({ fontSize: "14px" }),
    innerWidth: 400, requestAnimationFrame: (run: () => void) => setTimeout(run, 1), cancelAnimationFrame: clearTimeout,
    WebSocket: class { close() {} send() {} }, fetch: async () => new Response("{}", { status: 503 }), ...target(),
  };
  for (const [key, value] of Object.entries(globals)) vi.stubGlobal(key, value);
  vi.stubGlobal("window", globalThis);
}
beforeEach(() => {
  vi.resetModules();
  vi.unstubAllGlobals();
});

describe("a link to the phone app", () => {
  it("starts the app with a link that can't be read", async () => {
    browser("#open=%", "Phone");
    const app = await import("../phone/app.ts");
    expect(() => app.start()).not.toThrow();
  });

  it("opens only sessions that there are", async () => {
    browser("#open=made-up-session", "Phone");
    const app = await import("../phone/app.ts");
    app.start();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(app.getScreen().sessionId).toBeUndefined();
  });

  it("opens nothing while the phone is not connected", async () => {
    browser("#open=made-up-session", undefined);
    const app = await import("../phone/app.ts");
    app.start();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(app.getScreen()).toMatchObject({ step: "code", sessionId: undefined });
  });
});
