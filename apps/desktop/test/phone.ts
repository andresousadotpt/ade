// Checks the phone app in a window of the size of a phone, and the Phones dialog of the desktop app.
// The first part has a pretend server, the second part the real one with a pretend agent.
// Usage: node test/phone.ts [--target <cargo target folder>] [--shots <folder>] [--only page|chat|more|server] [--times <rounds>]
// Scrolling is checked once at normal speed and once 4 times slower. With --times, each round also has 6 times slower.
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { _electron, type CDPSession, type ElectronApplication, type Locator, type Page } from "playwright-core";
import type { AgentOption, ChangedFile, Changes, Option, Problem, Row, Shared } from "../../../packages/client/src/protocol.ts";
import { PhoneDoor } from "../../../packages/client/test/fake-phone-door.ts";
import { FakeServer } from "../../../packages/client/test/fake-server.ts";
import { Wire } from "../../../packages/client/test/wire.ts";
import { addTurn, CHART, compact, pictures, showPage, story, SUMMARY, think, THOUGHT } from "./chat-story.ts";
import { built, check, finish, folder, launch, root, shot, sleep, until } from "./harness.ts";

const at = process.argv.indexOf("--only");
const only = at > 0 ? process.argv[at + 1] : undefined;
const files = join(root, "packages/ui/phone/dist");
const id = (name: string) => `[data-testid="${name}"]`;

const ANDROID = {
  width: 412, height: 915, touch: 5, model: "Pixel 9",
  agent: "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36",
};
const IPHONE = {
  width: 393, height: 852, touch: 5, model: "",
  agent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1",
};

const fingers = new WeakMap<Page, CDPSession>();
/**
 * On Linux, Chromium passes an invented gesture on as touches only, and makes no click and no scrolling of them.
 * Touches that come one by one do work there.
 */
const byHand = process.platform === "linux";
const touch = (page: Page, type: "touchStart" | "touchMove" | "touchEnd", x?: number, y?: number) =>
  fingers.get(page)!.send("Input.dispatchTouchEvent", { type, touchPoints: x === undefined ? [] : [{ x, y: y! }] });
/** A real touch. Playwright has none for this kind of window, but it can say when a button is ready for one. */
async function tap(page: Page, what: string | Locator): Promise<void> {
  const target = typeof what === "string" ? page.locator(what).first() : what;
  await target.click({ trial: true });
  const { x, y, width, height } = (await target.boundingBox())!;
  if (byHand) {
    await touch(page, "touchStart", x + width / 2, y + height / 2);
    await touch(page, "touchEnd");
    return;
  }
  await fingers.get(page)!.send("Input.synthesizeTapGesture", { x: x + width / 2, y: y + height / 2, gestureSourceType: "touch" });
}

type PhoneWindow = {
  app: ElectronApplication; page: Page;
  /** The space that the keyboard leaves. Chrome on Android makes the page smaller. */
  height: (height: number) => Promise<void>;
  /** Folding, unfolding and turning. */
  size: (width: number, height: number) => Promise<void>;
  fling: (distance: number, speed?: number) => Promise<void>;
};
async function phone(name: string, address: string, kind: typeof ANDROID, before?: () => void): Promise<PhoneWindow> {
  const electron = (await import("electron")).default as unknown as string;
  const app = await _electron.launch({ executablePath: electron, args: [join(root, "apps/desktop/test/phone-window.cjs")], env: { ...(process.env as Record<string, string>), ADE_USER_DATA: join(folder, name) } });
  const page = await app.firstWindow();
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (e) => check("no page errors", false, String(e)));
  const devtools = await page.context().newCDPSession(page);
  fingers.set(page, devtools);
  const size = (width: number, height: number) => devtools.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2.625, mobile: true }).then(() => {});
  const height = (height: number) => size(kind.width, height);
  await height(kind.height);
  await devtools.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: kind.touch });
  await devtools.send("Emulation.setUserAgentOverride", { userAgent: kind.agent, userAgentMetadata: { platform: kind.model ? "Android" : "iOS", platformVersion: "16", architecture: "", model: kind.model, mobile: true } });
  // A page of an agent has no storage.
  await page.addInitScript(() => void (top === self && localStorage.setItem("ade:bench", "1")));
  // Only the part "more" looks at the question about notifications.
  if (name !== "phone-more") await page.addInitScript(() => void (top === self && localStorage.setItem("ade:notices-asked", "1")));
  if (before) await page.addInitScript(before);
  await page.goto(address);
  const fling = async (distance: number, speed = 4_000) => {
    if (byHand) {
      // Like the gesture below, it starts in the middle. A finger may leave the page.
      const [x, from, began] = [kind.width / 2, kind.height / 2, performance.now()];
      await touch(page, "touchStart", x, from);
      for (let done = 0; done < 1;) {
        await sleep(8);
        done = Math.min(1, ((performance.now() - began) / 1_000) * speed / Math.abs(distance));
        await touch(page, "touchMove", x, from + distance * done);
      }
      await touch(page, "touchEnd");
      return;
    }
    await devtools.send("Input.synthesizeScrollGesture", { x: kind.width / 2, y: kind.height / 2, yDistance: distance, speed, gestureSourceType: "touch", preventFling: false });
  };
  return { app, page, height, size, fling };
}

const step = (page: Page) => page.locator(id("phone")).getAttribute("data-step");
const freshness = async (page: Page) => (await page.locator(id("freshness")).textContent({ timeout: 100 }).catch(() => "")) ?? "";
const connected = (page: Page) => page.waitForFunction(() => window.__adeBench?.stats().connected, null, { timeout: 15_000 });
const option = (page: Page, name: string) => page.locator(`.card[data-state="open"] [data-option-id="${name}"]`);
/** The card above the composer. One shows at a time. */
const CARD = ".chat > .card";
/** Opens what is behind … in the header of a session, and touches one of it. */
async function inMenu(page: Page, what: string): Promise<void> {
  await tap(page, id("more"));
  await tap(page, id(what));
}
/** Nothing runs in the session any more. */
const turnEnds = (page: Page, label: string, ms?: number) => until(label, async () => (await page.locator(id("stop")).count()) === 0 && (await page.locator(CARD).count()) === 0, ms);
/** Touches an answer once touches count. */
async function pick(button: Locator): Promise<void> {
  await until("the approval stands still", async () => (await button.getAttribute("aria-disabled")) === null && (await button.isEnabled()));
  await tap(button.page(), button);
}
const visibility = (page: Page, state: "hidden" | "visible") => page.evaluate((state) => {
  Object.defineProperty(document, "visibilityState", { value: state, configurable: true });
  document.dispatchEvent(new Event("visibilitychange"));
}, state);
const fits = (page: Page) => page.evaluate(() => {
  const wide = [...document.querySelectorAll<HTMLElement>("button, input, textarea, h1, p, .card")].filter((e) => e.getBoundingClientRect().right > innerWidth + 0.5 || e.getBoundingClientRect().left < -0.5);
  return wide.length === 0 && document.documentElement.scrollWidth <= innerWidth;
});
/** Buttons that a thumb can't hit. */
const small = (page: Page, least: number, where = "") => page.evaluate(([least, where]) =>
  [...document.querySelectorAll<HTMLElement>(`${where} button:not(.tool-line)`)].filter((b) => b.offsetHeight < least).map((b) => `${b.textContent} ${b.offsetHeight}`), [least, where] as const);

/** Everything that the page saved. */
const saved = (page: Page): Promise<string> => page.evaluate(async () => {
  const all: unknown[] = [{ ...localStorage }, { ...sessionStorage }, history.state, document.cookie];
  for (const { name } of await indexedDB.databases()) {
    const db = await new Promise<IDBDatabase>((done, failed) => { const r = indexedDB.open(name!); r.onsuccess = () => done(r.result); r.onerror = failed; });
    for (const store of db.objectStoreNames) {
      all.push(await new Promise((done, failed) => { const r = db.transaction(store).objectStore(store).getAll(); r.onsuccess = () => done(r.result); r.onerror = failed; }));
    }
    db.close();
  }
  return JSON.stringify(all);
});

const OPTIONS: Option[] = [
  { id: "no", name: "No", kind: "reject_once" }, { id: "yes", name: "Yes", kind: "allow_once" }, { id: "always", name: "Yes, and don't ask again", kind: "allow_always" },
];

/**
 * Calls `window.beforePaint` in every frame, after the list has put its rows in place and before the
 * frame is painted. A timer is no good for this: it can run after the size changed and before the
 * page was laid out for it, and then it sees what nobody sees. Observers run in the order they were
 * made, so this has to start after the chat is open.
 */
const everyFrame = (page: Page) => page.evaluate(() => {
  const w = window as any;
  w.stopFrames?.();
  const dot = document.createElement("div");
  dot.style.cssText = "position:fixed;top:-9px;width:1px;height:1px";
  document.body.append(dot);
  const observer = new ResizeObserver(() => w.beforePaint?.());
  observer.observe(dot);
  let frame = requestAnimationFrame(function next() {
    dot.style.width = dot.style.width === "1px" ? "2px" : "1px";
    frame = requestAnimationFrame(next);
  });
  w.stopFrames = () => { cancelAnimationFrame(frame); observer.disconnect(); dot.remove(); w.beforePaint = w.stopFrames = undefined; };
});

/** Looks at every frame: no row in view may move up, and nothing may be blank. */
async function watch(page: Page): Promise<() => Promise<Seen>> {
  await everyFrame(page);
  await page.evaluate(() => {
    const t = document.querySelector('[data-testid="transcript"]')!;
    const s = ((window as any).seen = { frames: 0, wrong: 0, worst: 0, blank: 0, touched: 0, moved: 0 });
    let last = new Map<string, number>();
    (window as any).beforePaint = () => {
      const view = t.getBoundingClientRect();
      const now = new Map<string, number>();
      let covered = view.top;
      // The line of a folded turn is a row too, but without a number.
      for (const r of t.querySelectorAll<HTMLElement>(".rows > .row")) {
        const b = r.getBoundingClientRect();
        if (b.bottom <= view.top || b.top >= view.bottom) continue;
        if (r.dataset.index !== undefined) now.set(r.dataset.index, b.bottom);
        covered = Math.max(covered, b.bottom);
      }
      const moves = [...now].filter(([i]) => last.has(i)).map(([i, y]) => y - last.get(i)!);
      if (moves.length) {
        s.frames++;
        const against = Math.max(0, -Math.min(...moves));
        s.moved += Math.max(...moves);
        s.worst = Math.max(s.worst, against);
        if (against > 1) s.wrong++;
      }
      if (covered < view.bottom - 30) s.blank++;
      last = now;
    };
  });
  // Writing a position stops a list that still moves, so the app must wait with its corrections.
  await page.evaluate(() => {
    const t = document.querySelector('[data-testid="transcript"]')!;
    const own = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTop")!;
    const s = (window as any).seen;
    Object.assign(s, { early: 0, late: 0 });
    let written = Number.NaN;
    let byFinger = 0;
    t.addEventListener("scroll", () => { if (Math.abs(own.get!.call(t) - written) > 1) byFinger = performance.now(); });
    Object.defineProperty(t, "scrollTop", { configurable: true, get: () => own.get!.call(t), set: (value: number) => {
      if (performance.now() - byFinger < 100) s.early++; else s.late++;
      own.set!.call(t, value);
      written = own.get!.call(t);
    } });
  });
  return () => page.evaluate(() => {
    delete (document.querySelector('[data-testid="transcript"]') as any).scrollTop;
    const { seen } = window as any;
    (window as any).stopFrames();
    return seen;
  });
}
type Seen = { frames: number; wrong: number; worst: number; blank: number; moved: number; early: number; late: number };

/** A real phone is several times slower than the computer that runs this. */
const slower = (page: Page, rate: number) => fingers.get(page)!.send("Emulation.setCPUThrottlingRate", { rate });

const fromEnd = (page: Page) => page.evaluate(() => { const t = document.querySelector('[data-testid="transcript"]')!; return t.scrollHeight - t.clientHeight - t.scrollTop; });
const standsStill = (page: Page) => page.evaluate(async () => {
  const t = document.querySelector('[data-testid="transcript"]')!;
  for (let last = Number.NaN, since = performance.now(); performance.now() - since < 400;) {
    if (t.scrollTop !== last) [last, since] = [t.scrollTop, performance.now()];
    await new Promise(requestAnimationFrame);
  }
});
async function toEnd(page: Page): Promise<void> {
  await page.evaluate(() => window.__adeBench.scrollToIndex(1e9));
  await sleep(200);
  // The last row can be taller than the screen, so go on like a user.
  await page.evaluate(() => { const t = document.querySelector('[data-testid="transcript"]')!; t.scrollTop = t.scrollHeight; });
  await sleep(300);
  await until("the chat is at its end", async () => (await fromEnd(page)) < 2);
}

async function scrolling(main: PhoneWindow, rate: number, card: (rowId: string) => void, end: (rowId: string) => void): Promise<void> {
  const { page } = main;
  const speed = rate === 1 ? "" : `, ${rate} times slower`;
  // A new page knows no heights, so the list has corrections to make.
  await page.reload();
  await connected(page);
  await page.locator(id("row")).last().waitFor();
  await toEnd(page);
  await slower(page, rate);
  const stop = await watch(page);
  for (let i = 0; i < 6; i++) await main.fling(600);
  // It glides on for a while, and the correction comes after that.
  await standsStill(page);
  const seen = await stop();
  check(`scrolling up with a finger never jumps${speed}`, seen.frames > 50 && seen.moved > 3_000 && seen.wrong === 0, seen);
  check(`the app moves the list only when it stands still${speed}`, seen.early === 0 && seen.late > 0, seen);
  check(`no blank area while scrolling${speed}`, seen.blank === 0, seen);

  // A finger that rests on the end of the chat, when a new card arrives
  await toEnd(page);
  const devtools = fingers.get(page)!;
  const before = await page.locator(id("transcript")).evaluate((t) => t.clientHeight);
  const stopHeld = await watch(page);
  // Beside the cards, because lifting the finger from a button would answer.
  await devtools.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: 6, y: 300 }] });
  await sleep(50);
  const rowId = `held-${rate}-${cards++}`;
  card(rowId);
  // It takes its place from the chat.
  await until("the card is in the page", async () => (await page.locator(CARD).count()) === 1 && (await page.locator(id("transcript")).evaluate((t) => t.clientHeight)) < before - 100);
  await sleep(300);
  const held = await stopHeld();
  check(`a new card doesn't move what is under the finger${speed}`, held.frames > 10 && held.wrong === 0 && held.early + held.late === 0, held);
  await devtools.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await until(`the chat follows once the finger is gone${speed}`, async () => (await fromEnd(page)) < 2);
  end(rowId);
  await until("the card goes", async () => (await page.locator(CARD).count()) === 0);
  await until(`and the chat is still at its end${speed}`, async () => (await fromEnd(page)) < 2);
  await slower(page, 1);
}
let cards = 0;

const FOLDED = [411, 798] as const;
const UNFOLDED = [750, 830] as const;
const SIDEWAYS = [915, 412] as const;

/** Changes the size, and looks at every frame until the page stands still: which row is at the top, and how much of it is above the edge? */
async function folding(main: PhoneWindow, to: readonly [number, number]) {
  const { page } = main;
  await everyFrame(page);
  await page.evaluate(() => {
    const t = document.querySelector('[data-testid="transcript"]')!;
    const s = ((window as any).fold = { tops: [] as { index: string; part: number; width: number }[], clicked: undefined as string | null | undefined });
    (window as any).beforePaint = () => {
      const edge = t.getBoundingClientRect().top;
      for (const row of t.querySelectorAll<HTMLElement>('[data-testid="row"]')) {
        const { top, bottom } = row.getBoundingClientRect();
        if (bottom > edge + 1) return void s.tops.push({ index: row.dataset.index!, part: (edge - top) / (bottom - top), width: innerWidth });
      }
    };
    // A touch on an answer in the first frame with the new size
    window.addEventListener("resize", () => requestAnimationFrame(() => setTimeout(() => {
      const button = [...document.querySelectorAll<HTMLElement>('.card[data-state="open"] [data-option-id="yes"]')].at(-1);
      s.clicked = button?.ariaDisabled;
      button?.click();
    })), { once: true });
  });
  await sleep(100);
  await main.size(...to);
  await sleep(700);
  const result = await page.evaluate(() => { (window as any).stopFrames(); return (window as any).fold; }) as { tops: { index: string; part: number; width: number }[]; clicked: string | null | undefined };
  const first = result.tops[0]!;
  const changed = result.tops.filter((top) => top.width === to[0]);
  return { ...result, first, frames: changed.length, same: changed.length > 3 && changed.every((top) => top.index === first.index && Math.abs(top.part - first.part) < 0.06), last: result.tops.at(-1)! };
}

async function foldable(main: PhoneWindow, server: FakeServer, rate: number): Promise<void> {
  const { page } = main;
  const speed = rate === 1 ? "" : `, ${rate} times slower`;
  const answers = () => server.received.filter((m) => m.type === "answer").length;
  await main.size(...FOLDED);
  // This text needs the scroll bar of its box on the small screen only.
  const command = `printf ${"word ".repeat(100)}`;
  server.texts.set(`fold-${rate}`, command);
  server.add("s1", { kind: "ask", rowId: `fold-${rate}`, title: "Run this command?", detail: command, detailBytes: command.length, options: OPTIONS });
  await page.fill(id("composer"), "half a thought");
  await toEnd(page);
  await page.locator(CARD, { hasText: "printf" }).waitFor();
  await sleep(600);
  const [hellos, answered] = [server.received.filter((m) => m.type === "hello").length, answers()];
  await slower(page, rate);

  const rowId = `stream-${rate}`;
  const notes = () => page.locator(CARD).locator(id("ask-size")).count();
  check(`folded, a long command says that the box has more${speed}`, (await notes()) === 1);
  for (const [name, to, note] of [["unfolding", UNFOLDED, 0], ["folding", FOLDED, 1]] as const) {
    const end = await folding(main, to);
    check(`${name} at the end stays at the end${speed}`, (await fromEnd(page)) < 2, await fromEnd(page));
    check(`${name} starts the click guard again${speed}`, end.clicked === "true" && answers() === answered, end.clicked);
    check(`${name} says again whether the box has more${speed}`, (await notes()) === note);
    await until(`the answers can be used again after ${name}${speed}`, async () => (await option(page, "yes").last().getAttribute("aria-disabled")) === null);
  }

  server.add("s1", { kind: "text_start", rowId });
  const stream = setInterval(() => server.add("s1", { kind: "text_delta", rowId, text: "more " }), 30);
  try {
    for (const [name, to] of [["unfolding", UNFOLDED], ["folding", FOLDED]] as const) {
      await folding(main, to);
      await until(`${name} while text arrives stays at the end${speed}`, async () => (await fromEnd(page)) < 2, 1_000);
    }
    // In the middle, with a row that the top edge cuts
    await page.evaluate(() => window.__adeBench.scrollToIndex(700));
    await sleep(500);
    await main.fling(150, 1_000);
    await sleep(900);
    for (const [name, to] of [["unfolding", UNFOLDED], ["folding", FOLDED]] as const) {
      const middle = await folding(main, to);
      check(`${name} while reading keeps the same row at the top, in every frame${speed}`, middle.same, { frames: middle.frames, first: middle.first, last: middle.last });
    }
  } finally {
    clearInterval(stream);
    server.add("s1", { kind: "text_end", rowId });
  }
  await slower(page, 1);
  check(`the text in the composer is still there${speed}`, (await page.inputValue(id("composer"))) === "half a thought");
  check(`the connection did not start again${speed}`, server.received.filter((m) => m.type === "hello").length === hellos && (await page.evaluate(() => window.__adeBench.stats().connected)));
  check(`nothing was answered by folding${speed}`, answers() === answered);
  const { gaps, duplicates, maxRowsInDom } = await page.evaluate(() => window.__adeBench.stats());
  check(`nothing was lost or repeated${speed}`, gaps === 0 && duplicates === 0 && maxRowsInDom <= 150, { gaps, duplicates, maxRowsInDom });
  await page.fill(id("composer"), "");
  server.add("s1", { kind: "ask_end", rowId: `fold-${rate}`, answer: null });
  await main.size(ANDROID.width, ANDROID.height);
}

/** Open and sideways: one column, with lines that are short enough to read. */
async function wide(main: PhoneWindow, server: FakeServer): Promise<void> {
  const { page } = main;
  server.add("s1", { kind: "ask", rowId: "wide", title: "Run this command?", detail: "git status", detailBytes: 10, options: OPTIONS });
  await page.locator(CARD).waitFor();
  await toEnd(page);
  for (const [name, [width, height]] of [["unfolded", UNFOLDED], ["sideways", SIDEWAYS]] as const) {
    await main.size(width, height);
    await sleep(700);
    const sizes = await page.evaluate(() => {
      const box = (what: string) => document.querySelector(what)!.getBoundingClientRect();
      const [row, button, composer, chat] = [box(".row.text"), box(".ask-options button"), box(".composer"), box(".transcript")];
      return { row: row.width, button: button.width, composer: composer.width, chat: chat.height, middle: Math.abs(row.left + row.width / 2 - innerWidth / 2) };
    });
    check(`${name}, lines and buttons are not too wide`, sizes.row <= 680 && sizes.button <= 460 && sizes.composer <= 680 && sizes.middle <= 10, sizes);
    check(`${name}, everything fits`, await fits(page));
    await shot(page, `${name}-chat`);
  }
  const room = () => page.locator(id("transcript")).evaluate((t) => t.clientHeight);
  check("sideways, some of the chat stays above the card", (await room()) >= 60, await room());
  await main.size(915, 200);
  await tap(page, id("composer"));
  await sleep(500);
  const place = await page.evaluate(() => ({ send: document.querySelector('.composer-bar')!.getBoundingClientRect().bottom, chat: document.querySelector('[data-testid="transcript"]')!.clientHeight }));
  check("sideways with the keyboard, the composer and some of the chat are in view", place.send <= 200 && place.chat >= 60, place);
  check("and no card that nobody could read", !(await page.locator(CARD).isVisible()));
  await main.size(...SIDEWAYS);
  await until("it is back after the keyboard", () => page.locator(CARD).isVisible());
  server.add("s1", { kind: "ask_end", rowId: "wide", answer: null });
  await until("sideways without a card, there is room for the chat", async () => (await room()) > 200);
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  await main.size(ANDROID.width, ANDROID.height);
  await sleep(300);
}

async function page(): Promise<void> {
  const server = await new FakeServer().start();
  const door = await new PhoneDoor(server, files).start();
  server.status = "needs_you";
  server.agents = [{ id: "one", name: "Example Agent" }];
  server.add("s1", { kind: "user", rowId: "u1", text: "Fix the login" });
  for (let i = 0; i < 1_500; i++) {
    const rowId = `t${i}`;
    if (i % 4 === 3) server.add("s1", { kind: "tool_start", rowId, verb: "Read", target: `src/file-${i}.ts` }, { kind: "tool_end", rowId, ok: true, result: "12 lines", preview: "", outputBytes: 0 });
    else server.add("s1", { kind: "text_start", rowId }, { kind: "text_delta", rowId, text: `Row ${i}. ${"The loop is fixed and the tests pass. ".repeat(1 + (i * 7) % 9)}\n\n${i % 5 === 0 ? "```ts\nconst a = 1;\nconst b = 2;\n```\n" : ""}` }, { kind: "text_end", rowId });
  }
  const long = `pnpm db:migrate --url=${"x".repeat(300)}\n${"echo step\n".repeat(40)}rm -rf build\u202E`;
  const ask = (rowId: string, detail: string) => server.add("s1", { kind: "ask", rowId, title: "Run this command?", detail: detail.slice(0, 200), detailBytes: Buffer.byteLength(detail), options: OPTIONS });
  const end = (rowId: string) => server.add("s1", { kind: "ask_end", rowId, answer: null });
  server.add("s2", { kind: "user", rowId: "u1", text: "Another session" });
  server.texts.set("a1", long);
  ask("a1", long);

  const windows: ElectronApplication[] = [];
  const logs: string[] = [];
  try {
    // The dialog on the computer
    const desktop = await launch({ ADE_URL: server.url, ADE_TOKEN: server.token, ADE_USER_DATA: join(folder, "desktop") });
    windows.push(desktop.app);
    desktop.page.on("console", (m) => logs.push(m.text()));
    await desktop.page.click(id("rail-settings"));
    await desktop.page.click(id("open-phones"));
    await desktop.page.locator(id("phone-address")).waitFor();
    check("the page shows the address", (await desktop.page.locator(id("phone-address")).textContent()) === door.address);
    check("no code is made without a click", door.code === undefined);
    await desktop.page.click(id("phone-code-new"));
    await desktop.page.locator(id("phone-code")).waitFor();
    const code = (await desktop.page.locator(id("phone-code")).textContent())!;
    check("it shows the code and its time", code === door.code?.code && /It works once, for (5:00|4:5\d)$/.test((await desktop.page.locator(id("phone-code-time")).textContent())!), code);
    check("the QR code has the address", (await desktop.page.locator(`${id("qr")}`).getAttribute("aria-label")) === `QR code for ${door.address}`);

    // Connecting
    const main = await phone("phone-1", door.address, ANDROID);
    windows.push(main.app);
    const { page } = main;
    page.on("console", (m) => logs.push(m.text()));
    await page.locator(id("code-screen")).waitFor();
    check("Android gets the code screen at once, with its model as the name", (await page.inputValue(id("phone-name"))) === "Pixel 9");
    check("nothing is wider than the phone", await fits(page));
    check("the button waits for a whole code", await page.locator(id("connect")).isDisabled());
    await tap(page, id("code"));
    await page.keyboard.type("zzzzzz");
    await main.height(560);
    await sleep(200);
    const over = await page.evaluate(() => document.querySelector('[data-testid="connect"]')!.getBoundingClientRect().bottom <= innerHeight);
    check("the keyboard doesn't hide the button", over);
    await tap(page, id("connect"));
    await until("a wrong code is explained", async () => ((await page.locator(id("code-problem")).textContent()) ?? "").includes("didn't work"));
    check("the code is empty again, and the field has the focus", await page.evaluate(() => document.activeElement?.matches('[data-testid="code"]') === true && (document.activeElement as HTMLInputElement).value === ""));
    await main.height(ANDROID.height);
    await page.keyboard.type(`${code.slice(0, 3).toLowerCase()} ${code.slice(3)}`);
    await shot(page, "code");
    await page.keyboard.press("Enter");
    await page.locator(id("sessions")).waitFor();
    await connected(page);
    check("the key is out of reach of the page", (await page.evaluate(() => document.cookie)) === "" && !(await saved(page)).includes(door.phones[0]!.key));
    await until("the computer sees the phone, and the code goes away", async () => (await desktop.page.locator(id("phone")).count()) === 1 && (await desktop.page.locator(id("phone-code")).count()) === 0);

    // The list
    check("it is grouped by what needs you", (await page.locator(`${id("group-needs_you")} .session`).count()) === 2);
    check("the Home Screen is offered after connecting", (await page.locator(id("offer")).count()) === 1);
    check("its words fit any browser", !/Chrome|Edge|Safari/.test((await page.locator(id("offer")).textContent())!));
    await main.size(...UNFOLDED);
    await sleep(300);
    await shot(page, "unfolded-sessions");
    check("unfolded, the list is one column of a readable width", (await page.locator(".session").first().boundingBox())!.width <= 680 && (await fits(page)));
    await main.size(ANDROID.width, ANDROID.height);
    await tap(page, id("offer-close"));
    await until("and goes away", async () => (await page.locator(id("offer")).count()) === 0);
    check("everything in the list is large enough to touch", (await small(page, 48)).length === 0, await small(page, 48));

    // Looking for one
    await tap(page, id("search-open"));
    await page.keyboard.type("no such session");
    await until("a search without a result says so", async () => (await page.locator(id("nothing-found")).count()) === 1 && (await page.locator(".session").count()) === 0);
    check("its buttons are large enough to touch", (await small(page, 44)).length === 0 && (await fits(page)), await small(page, 44));
    await tap(page, id("search-close"));
    await until("ending it shows all of them", async () => (await page.locator(".session").count()) === 2);
    await tap(page, id("filter"));
    await page.locator(id("filter-choice")).first().waitFor();
    check("the filter is large enough to touch", (await small(page, 48, ".popover")).length === 0 && (await fits(page)), await small(page, 48, ".popover"));
    await shot(page, "filter");
    await tap(page, `${id("filter-choice")}[data-kind="state"][data-value="working"]`);
    await until("a filter limits the list, and a line says to what", async () => (await page.locator(".session").count()) === 0 && (await page.locator(".filter-line").textContent())!.startsWith("Only "));
    await shot(page, "filtered");
    await tap(page, id("filter-clear"));
    await until("and it can be taken away", async () => (await page.locator(".session").count()) === 2 && (await page.locator(".filter-line").count()) === 0);

    // Approving
    await tap(page, id("session-s1"));
    await page.locator('[data-testid="ask-size"][data-complete]').waitFor();
    const detail = await page.locator(`.card[data-state="open"] ${id("ask-detail")}`).textContent();
    check("the whole command is there, with hidden characters visible", detail === `${long.slice(0, -1)}<U+202E>`);
    check("it says that the box has more", ((await page.locator(id("ask-size")).textContent()) ?? "").includes("Scroll in the box"));
    const buttons = await page.locator(`.card[data-state="open"] ${id("ask-option")}`).evaluateAll((all) => all.map((b) => ({ id: (b as HTMLElement).dataset.optionId, ...b.getBoundingClientRect().toJSON() })));
    check("refusing comes last, apart from the rest", buttons.map((b) => b.id).join() === "yes,always,no" && buttons[2].top - buttons[1].bottom > buttons[1].top - buttons[0].bottom + 10, buttons);
    check("the buttons are 48 pixels high and have the full width", buttons.every((b) => b.height >= 48 && b.width === buttons[0].width && b.width > 300), buttons);
    await until("the approval is in view", async () => (await option(page, "no").boundingBox())!.y < 915);
    await until("the buttons can be used", async () => (await option(page, "no").getAttribute("aria-disabled")) === null);
    await shot(page, "approval-long");
    // One at a time, and the one that waits the longest comes first. Another one takes its place.
    ask("a2", "git push");
    await until("the chat says that another one waits", async () => (await page.locator(".row .waiting").count()) === 2);
    check("but its card waits for the first one", (await page.locator(".card").count()) === 1 && !(await page.locator(CARD).textContent())!.includes("git push"));
    await page.evaluate(() => {
      const observer = new MutationObserver(() => {
        const card = document.querySelector(".chat > .card");
        const button = card?.textContent!.includes("git push") ? card.querySelector<HTMLElement>('[data-option-id="yes"]') : undefined;
        if (!button) return;
        observer.disconnect();
        requestAnimationFrame(() => { button.click(); (window as any).clicked = true; });
      });
      observer.observe(document.body, { subtree: true, childList: true, characterData: true });
    });
    await pick(option(page, "no"));
    await page.waitForFunction(() => (window as any).clicked);
    await sleep(100);
    const given = () => server.received.filter((m) => m.type === "answer").map((m) => `${m.rowId} ${m.optionId}`).join();
    check("a touch right after it appears does not count", given() === "a1 no", given());
    await pick(option(page, "yes"));
    await until("the answer reaches the server", async () => given() === "a1 no,a2 yes");
    await until("the cards say so", async () => (await page.locator('.row .card[data-state="answered"]').count()) === 2 && (await page.locator(CARD).count()) === 0);
    await sleep(300);
    check("the chat still follows its end after the card is gone", (await fromEnd(page)) < 2, await fromEnd(page));

    // Writing, with the keyboard
    await tap(page, id("composer"));
    await main.height(560);
    await sleep(300);
    const place = await page.evaluate(() => {
      const box = (name: string) => document.querySelector(`[data-testid="${name}"]`)!.getBoundingClientRect();
      const t = document.querySelector('[data-testid="transcript"]')!;
      return { send: document.querySelector('.composer-bar')!.getBoundingClientRect().bottom, top: box("back").top, end: t.scrollHeight - t.clientHeight - t.scrollTop };
    });
    check("the composer is above the keyboard, the header stays, and the chat stays at its end", place.send <= 560 && place.top >= 0 && place.end < 2, place);
    await page.keyboard.type("first line");
    await page.keyboard.press("Enter");
    await page.keyboard.type("second line");
    check("Enter makes a new line", (await page.inputValue(id("composer"))) === "first line\nsecond line");
    await tap(page, id("send"));
    await until("the message arrives", async () => server.received.some((m) => m.type === "prompt" && m.text === "first line\nsecond line"));
    await until("the field is empty", async () => (await page.inputValue(id("composer"))) === "");
    check("the keyboard stays open", await page.evaluate(() => document.activeElement?.matches("textarea") === true));
    check("fields are large enough that an iPhone doesn't zoom", await page.evaluate(() => Number.parseFloat(getComputedStyle(document.querySelector("textarea")!).fontSize) >= 16));
    await main.height(ANDROID.height);
    await tap(page, id("stop"));
    await until("Stop reaches the server", async () => server.received.some((m) => m.type === "stop"));

    // What to do instead. The agent reads it at the next step, so it is told no right after that.
    server.about.set("s1", { ...server.about.get("s1"), steers: true, status: "needs_you" });
    server.tell("s1", { steers: true, status: "needs_you", waiting: "approval" });
    ask("a3", "pnpm db:migrate");
    await page.locator(CARD, { hasText: "pnpm db:migrate" }).waitFor();
    const placeholder = () => page.locator(id("composer")).getAttribute("placeholder");
    await until("the field says what it is for", async () => (await placeholder()) === "Tell it what to do instead");
    await shot(page, "approval-short");
    await tap(page, id("composer"));
    await page.keyboard.type("Only show what it would do");
    await until("and what sending does", async () => (await page.locator(id("instead")).textContent()) === "Rejects it, and sends this");
    await shot(page, "instead");
    await tap(page, id("send"));
    await until("it refuses this one", async () => given() === "a1 no,a2 yes,a3 no");
    const [sentText, sentNo] = [server.received.findIndex((m) => m.type === "prompt" && m.text === "Only show what it would do"), server.received.findIndex((m) => m.type === "answer" && m.rowId === "a3")];
    check("and the text is there before the no", sentText >= 0 && sentText < sentNo, [sentText, sentNo]);
    await until("the field is for messages again", async () => (await page.inputValue(id("composer"))) === "" && (await placeholder()) !== "Tell it what to do instead");

    // Words that were begun before an approval came refuse nothing.
    await page.keyboard.type("One more thing");
    ask("a5", "git fetch");
    await page.locator(CARD, { hasText: "git fetch" }).waitFor();
    check("words from before are a message", (await page.locator(id("instead")).count()) === 0);
    await tap(page, id("send"));
    await until("they are sent", async () => server.received.some((m) => m.type === "prompt" && m.text === "One more thing"));
    check("and the approval still waits", given() === "a1 no,a2 yes,a3 no" && (await page.locator(CARD).count()) === 1, given());
    end("a5");
    await page.evaluate(() => (document.activeElement as HTMLElement).blur());
    await until("no card is left", async () => (await page.locator(CARD).count()) === 0);

    // Scrolling with a finger
    const at = process.argv.indexOf("--times");
    const times = at > 0 ? Number(process.argv[at + 1]) : 1;
    for (let n = 0; n < times; n++) {
      for (const rate of at > 0 ? [1, 4, 6] : [1, 4]) await scrolling(main, rate, (rowId) => ask(rowId, "git status"), end);
    }
    for (const rate of [1, 4]) await foldable(main, server, rate);
    await wide(main, server);
    ask("a4", "git status");
    check("none of that answered an approval", given() === "a1 no,a2 yes,a3 no", given());
    for (let i = 0; i < 4; i++) await main.fling(600);
    await sleep(500);
    const rested = await page.evaluate(() => ({ shift: document.querySelector<HTMLElement>(".rows")!.style.transform, rows: window.__adeBench.stats().maxRowsInDom }));
    check("rows in the page stay under 150", rested.rows <= 150, rested);

    // Back and forward
    await page.evaluate(() => history.back());
    await page.locator(id("sessions")).waitFor();
    await page.evaluate(() => history.forward());
    await page.locator(id("chat")).waitFor();
    await tap(page, id("back"));
    await page.locator(id("sessions")).waitFor();
    await tap(page, id("session-s2"));
    await until("another session opens", async () => (await page.locator(id("row")).first().textContent({ timeout: 200 }).catch(() => "")) === "Another session");
    await page.goBack();
    await page.locator(id("sessions")).waitFor();
    await tap(page, id("session-s1"));
    await page.locator(id("chat")).waitFor();
    check("the reading position is still there", await page.evaluate(() => { const t = document.querySelector('[data-testid="transcript"]')!; return t.scrollHeight - t.clientHeight - t.scrollTop > 2_000; }));
    await toEnd(page);
    await option(page, "yes").last().waitFor();

    // Sleeping
    await page.fill(id("composer"), "still writing");
    const before = server.received.length;
    await visibility(page, "hidden");
    await sleep(31_000);
    check("a page that stays hidden closes its connection", door.connections === 0, door.connections);
    server.add("s1", { kind: "text_start", rowId: "late" }, { kind: "text_delta", rowId: "late", text: "While you slept" }, { kind: "text_end", rowId: "late" });
    const asked = server.requests.filter((r) => r.includes("/rows")).length;
    await visibility(page, "visible");
    await until("it is up to date at once", async () => (await page.locator(".row.text").last().textContent()) === "While you slept", 2_000);
    check("it catches up by number", server.requests.filter((r) => r.includes("/rows")).length === asked);
    await visibility(page, "hidden");
    await visibility(page, "visible");
    await connected(page);
    // The end of the old one can arrive a moment later.
    await until("the old connection is gone", async () => door.connections === 1);
    check("a short sleep also gets a new connection", server.received.slice(before).filter((m) => m.type === "hello").length === 2, server.received.slice(before));

    // Out of reach
    door.wire.reachable = false;
    await until("it says that the computer is out of reach", async () => (await freshness(page)).includes("Can't reach localhost. Tailscale may be off."));
    check("the session stays readable, and the composer keeps its text", (await page.locator(id("row")).count()) > 3 && (await page.inputValue(id("composer"))) === "still writing");
    check("approvals wait", await option(page, "yes").last().isDisabled());
    const count = server.received.length;
    await tap(page, id("send"));
    await sleep(200);
    check("nothing is sent, and the text stays", (await page.inputValue(id("composer"))) === "still writing");
    door.wire.reachable = true;
    await connected(page);
    await until("the message about it goes away", async () => (await freshness(page)) === "");
    await sleep(500);
    check("nothing is sent later by itself", server.received.slice(count).every((m) => ["hello", "watching", "subscribe", "unsubscribe", "ping"].includes(m.type)), server.received.slice(count));

    // An answer into the void
    door.wire.silent = true;
    await pick(option(page, "yes").last());
    await until("the answer is on its way", async () => (await page.locator(CARD, { hasText: "Sending" }).count()) === 1);
    await until("a lost answer is noticed within 6 seconds", async () => (await freshness(page)) !== "", 6_500);
    door.wire.cut();
    door.wire.silent = false;
    await connected(page);
    await until("the approval can be answered again", async () => option(page, "yes").last().isEnabled());
    check("the lost answer was not sent later", given() === "a1 no,a2 yes,a3 no", given());

    // Starting again
    await page.evaluate(() => history.back());
    await page.locator(id("sessions")).waitFor();
    await sleep(2_300);
    server.beforeRows = () => new Promise(() => {});
    await page.reload();
    await page.locator(id("session-s1")).waitFor();
    await tap(page, id("session-s1"));
    await until("saved rows show before the server answers", async () => (await page.locator(".row.text").last().textContent({ timeout: 200 }).catch(() => "")) === "While you slept");
    server.beforeRows = async () => {};

    // Another phone: an iPhone
    const apple = await phone("phone-2", door.address, IPHONE, () => {
      Object.defineProperty(navigator, "standalone", { value: false });
      // Safari 17 has no field that grows by itself.
      const supports = CSS.supports.bind(CSS) as (...args: string[]) => boolean;
      CSS.supports = (...args: string[]) => args[0] !== "field-sizing" && supports(...args);
    });
    windows.push(apple.app);
    await apple.page.locator(id("home-screen")).waitFor();
    check("an iPhone hears about the Home Screen first", (await apple.page.locator(id("home-screen")).textContent())!.includes("Add to Home Screen") && (await fits(apple.page)));
    await shot(apple.page, "iphone-home-screen");
    await tap(apple.page, id("stay-in-tab"));
    await apple.page.fill(id("code"), door.newCode().code);
    await apple.page.fill(id("phone-name"), "Evil\u202E <b>phone</b>");
    await tap(apple.page, id("connect"));
    await connected(apple.page);
    await tap(apple.page, id("session-s1"));
    await apple.page.locator(".card").first().waitFor();
    check("a session fits on the iPhone too", await fits(apple.page));
    await apple.page.fill(id("composer"), "one\ntwo\nthree\nfour");
    check("the field grows with its text in Safari 17 too", await apple.page.evaluate(() => { const t = document.querySelector("textarea")!; return Number.parseFloat(t.style.height) > 80 && t.scrollHeight <= t.clientHeight + 1; }));
    await apple.page.evaluate(() => { document.documentElement.style.fontSize = "26px"; visualViewport!.dispatchEvent(new Event("resize")); });
    await sleep(300);
    check("very large text still fits", await fits(apple.page));
    await shot(apple.page, "iphone-large-text");
    await apple.page.evaluate(() => { document.documentElement.style.fontSize = ""; visualViewport!.dispatchEvent(new Event("resize")); });
    await apple.height(420);
    await sleep(200);
    check("with the keyboard, the composer is in view", await apple.page.evaluate(() => document.querySelector('.composer-bar')!.getBoundingClientRect().bottom <= 420));
    await until("the computer shows both phones", async () => (await desktop.page.locator(id("phone")).count()) === 2);
    check("a phone's name is plain text with hidden characters visible", ((await desktop.page.locator(id("phone")).last().textContent()) ?? "").startsWith("Evil<U+202E> <b>phone</b>"));
    door.shownAddress = "https://computer.example.ts.net";
    await desktop.page.click(id("phone-code-new"));
    await desktop.page.locator(id("phone-code")).waitFor();
    await until("the command is there", async () => (await desktop.page.locator("summary").count()) === 1);
    check("the command for Tailscale Serve is folded away once phones are connected", !(await desktop.page.locator(id("command")).isVisible()));
    await shot(desktop.page, "phones-dialog");
    await desktop.page.click("summary");
    check("the warning about the public list comes before the command", await desktop.page.evaluate(() => {
      const [warning, command] = ["serve-warning", "command"].map((name) => document.querySelector(`[data-testid="${name}"]`)!);
      return warning!.textContent!.includes("public list") && warning!.compareDocumentPosition(command!) === Node.DOCUMENT_POSITION_FOLLOWING;
    }));
    check("the command is right", (await desktop.page.locator(id("command")).textContent()) === `tailscale serve --bg --https=443 http://127.0.0.1:${door.port}`);
    // The real one would overwrite the clipboard of whoever runs this.
    await desktop.page.evaluate(() => { document.execCommand = (name) => { (window as any).copied = `${name} ${getSelection()}`; return true; }; });
    await desktop.page.click(id("copy"));
    check("one click copies it", (await desktop.page.evaluate(() => (window as any).copied as string)).startsWith("copy tailscale serve"));
    check("the page fits", await desktop.page.locator(id("phones")).evaluate((e) => e.scrollWidth <= e.clientWidth));
    await shot(desktop.page, "phones-dialog-serve");
    server.phones = undefined;
    await desktop.page.locator(id("phones-off")).waitFor();
    check("without a port for phones, it says how to turn it on", ((await desktop.page.locator(id("phones-off")).textContent()) ?? "").includes("ADE_PHONE_PORT=7422"));
    await shot(desktop.page, "phones-dialog-off");
    server.phones = door;

    // Removing
    await sleep(2_300);
    check("the phone has saved sessions", (await saved(page)).includes("While you slept"));
    await desktop.page.locator(id("phone")).first().locator(id("phone-remove")).click();
    await sleep(200);
    check("removing asks once more", door.phones.length === 2);
    await desktop.page.click(id("phone-remove-sure"));
    await until("the removed phone shows the code screen", async () => (await step(page)) === "code", 1_500);
    check("and says why", (await page.locator(id("removed")).count()) === 1);
    await sleep(300);
    check("its saved sessions are gone", !/While you slept|Fix the login|Pixel/.test(await saved(page)), await saved(page));
    await sleep(700);
    check("it stops connecting", door.connections === 1);
    await page.evaluate(() => history.back()).catch(() => {});
    await sleep(200);
    check("going back shows nothing of them", (await step(page)) === "code");

    // Removed while it slept: the socket only says "refused"
    await visibility(apple.page, "hidden");
    door.wire.reachable = false;
    door.remove(door.phones[0]!.id);
    door.wire.reachable = true;
    await sleep(300);
    await visibility(apple.page, "visible");
    await until("the other phone notices too", async () => (await step(apple.page)) === "code", 3_000);

    // Leaving
    await page.fill(id("code"), door.newCode().code);
    await tap(page, id("connect"));
    await connected(page);
    check("the same phone can connect again", (await page.locator(id("session-s1")).count()) === 1);
    await tap(page, id("menu"));
    await tap(page, id("disconnect"));
    await tap(page, id("disconnect-sure"));
    await until("Disconnect this phone works", async () => (await step(page)) === "code" && door.phones.length === 0);
    check("it is not told that someone removed it", (await page.locator(id("removed")).count()) === 0);
    await sleep(300);
    check("and nothing is left", !/Fix the login|ade:phone/.test(await saved(page)));

    check("no code, key or name is in a log", !logs.some((l) => l.includes(code) || l.includes("Pixel") || l.includes("Evil")), logs);
  } finally {
    for (const app of windows) await app.close().catch(() => {});
    await door.stop();
    await server.stop();
  }
}

/** Images, folded turns, and messages that wait. */
async function chat(): Promise<void> {
  const server = await new FakeServer().start();
  const door = await new PhoneDoor(server, files).start();
  server.agents = [{ id: "claude", name: "Claude" }];
  story(server);
  for (const session of ["pay", "limits", "invoices"]) server.add(session, { kind: "notice", rowId: "n0", level: "info", text: "Started" });
  for (let i = 0; i < 40; i++) addTurn(server, "invoices", `t${i}`, { ask: `Invoice step ${i}`, work: 30, minutes: 5 + i, answer: `Step ${i} is done. ${"All tests pass, and the old route is gone. ".repeat(1 + (i * 5) % 7)}` });
  const windows: ElectronApplication[] = [];
  try {
    const main = await phone("phone-chat", door.address, ANDROID);
    windows.push(main.app);
    const { page } = main;
    const images = await pictures(page, server, {
      before: { name: "checkout-before.png", width: 750, height: 1334, draw: "before" },
      after: { name: "checkout-after.png", width: 750, height: 1334, draw: "after" },
    });
    addTurn(server, "pay", "pay", { ask: "Show me how checkout looks on a small phone when you're done.", work: 40, changed: true, images: [[images.before, images.after]], answer: "The Pay button is visible again on all six phone sizes that I tried." });
    await page.fill(id("code"), door.newCode().code);
    await tap(page, id("connect"));
    await connected(page);

    await tap(page, id("session-pay"));
    const tiles = page.locator(id("image"));
    await until("images are shown on the phone", async () => (await page.locator(`${id("image")} img[src^="blob:"]`).count()) === 2);
    check("the card has the changes, and a button for them", (await page.locator(id("result")).count()) === 1 && (await page.locator(id("see-changes")).count()) === 1);
    check("everything fits", await fits(page));
    const pair = await page.locator(".pair figure").evaluateAll((all) => all.map((one) => ({ words: one.querySelector("figcaption")!.textContent, ...one.querySelector(".tile")!.getBoundingClientRect().toJSON() })));
    check("before and after stand side by side, in the shape of a phone", pair.map(({ words }) => words).join() === "Before,After" && pair[0].top === pair[1].top && pair[0].height > pair[0].width * 1.7 && pair[0].width > 170, pair);
    await shot(page, "4-phone-image");
    await tap(page, tiles.last());
    const viewer = page.locator(id("viewer"));
    await viewer.waitFor();
    const name = () => viewer.locator("h2").textContent();
    const ready = async (wanted: string) => (await name()) === wanted && (await viewer.locator(".viewer-stage").getAttribute("data-busy")) === null;
    await until("a touch opens the image", () => ready("checkout-after.png"));
    check("the buttons of the viewer are large enough to touch", (await small(page, 48, ".viewer header")).length === 0, await small(page, 48, ".viewer header"));
    await shot(page, "5-phone-viewer");
    await fingers.get(page)!.send("Input.synthesizeScrollGesture", { x: 200, y: 400, xDistance: 180, speed: 1_200, gestureSourceType: "touch", preventFling: true });
    await until("a swipe goes to the image before", () => ready("checkout-before.png"));
    const scale = () => viewer.locator(".viewer-stage img").evaluate((e) => new DOMMatrix(getComputedStyle(e).transform).a);
    const fit = await scale();
    await fingers.get(page)!.send("Input.synthesizePinchGesture", { x: 200, y: 400, scaleFactor: 2, gestureSourceType: "touch" });
    await until("two fingers zoom", async () => (await scale()) > fit * 1.5);
    await tap(page, id("viewer-close"));
    await until("the viewer closes", async () => (await viewer.count()) === 0);

    await page.goBack();
    await tap(page, id("session-invoices"));
    const lines = page.locator(id("fold"));
    await until("turns are folded", async () => (await lines.count()) > 2 && (await page.locator(".row.tool").count()) === 0);
    await until("a folded chat is at its end", async () => (await fromEnd(page)) < 2);
    check("the line is large enough to touch", (await small(page, 44, ".rows")).length === 0, await small(page, 44, ".rows"));
    const seen = await watch(page);
    for (let i = 0; i < 4; i++) { await main.fling(1_200); await sleep(700); }
    const moved = await seen();
    check("scrolling through folded turns never jumps, and is never blank", moved.frames > 50 && moved.moved > 2_000 && moved.wrong === 0 && moved.blank === 0, moved);
    const line = lines.nth(Math.floor((await lines.count()) / 2));
    await line.scrollIntoViewIfNeeded();
    await sleep(500);
    const words = await line.textContent();
    const top = async () => (await page.locator(id("fold"), { hasText: words! }).boundingBox())!.y;
    // At the moment of the touch, because the tool that touches may scroll a little before it.
    await page.evaluate(() => document.addEventListener("click", (event) => {
      (window as any).touchedAt = (event.target as Element).closest('[data-testid="fold"]')?.getBoundingClientRect().top;
    }, { capture: true, once: true }));
    await tap(page, page.locator(id("fold"), { hasText: words! }));
    await until("a touch opens a turn", async () => (await page.locator(".row.tool").count()) > 3);
    await sleep(500);
    const before = await page.evaluate(() => (window as any).touchedAt as number);
    check("its line stays in its place", Math.abs((await top()) - before) < 1, [before, await top()]);

    await page.goBack();
    server.busy.add("limits");
    server.add("limits", { kind: "user", rowId: "l-u", text: "Each API key should get at most 100 requests a minute." });
    await tap(page, id("session-limits"));
    await page.fill(id("composer"), "Use 200 a minute for paid keys");
    await tap(page, id("send"));
    await until("a message waits on the phone too", async () => (await page.locator(id("waiting")).count()) === 1);
    check("the words and buttons of a message that waits fit", (await fits(page)) && (await small(page, 44, ".waiting-messages")).length === 0, await small(page, 44, ".waiting-messages"));
    await shot(page, "6-phone-waiting");
    server.files = ["src/reports/orders.ts", "test/reports/orders.test.ts", "src/middleware/auth.ts", "db/migrations/0042_session_index.sql", "src/db/client.ts", "README.md", "docs/my notes.md"];
    await page.fill(id("composer"), "");
    await tap(page, id("composer"));
    await page.keyboard.type("Look at @");
    await until("the phone lists files too", async () => (await page.locator(id("suggestion")).count()) === 7);
    check("its rows are large enough for a thumb", (await fits(page)) && (await page.locator(id("suggestion")).first().evaluate((e) => e.clientHeight)) >= 44);
    await shot(page, "8-phone-files");
    const round = await page.locator(id("send")).evaluate((button) => { const { width, height } = button.getBoundingClientRect(); return [width, height]; });
    check("the button to send is round, and large enough for a finger", round[0] === 44 && round[1] === 44, round.join(" "));
    await tap(page, page.locator(id("suggestion"), { hasText: "auth.ts" }));
    await until("a touch takes a file", async () => (await page.inputValue(id("composer"))) === "Look at @\u00a0auth.ts " && (await page.locator(".chips mark").count()) === 1);
    await shot(page, "9-phone-chip");
    await page.fill(id("composer"), "");

    // Values and commands with secrets are answered on the computer
    server.add("limits", { kind: "command", rowId: "c0", command: "pnpm db:check", names: ["DATABASE_URL"], environment: "development", folder: "", state: "running" },
      { kind: "command_end", rowId: "c0", state: "done", exitCode: 0, ms: 1_200, hidden: 1 },
      { kind: "user", rowId: "ade-1", text: "DATABASE_URL is available", from: "ade" },
      { kind: "secret", rowId: "v1", name: "STRIPE_TEST_KEY", reason: "to run the checkout tests", usedFor: "pnpm test checkout", environment: "development", project: "acme-api" });
    server.tell("limits", { status: "needs_you", waiting: "value" });
    const asked = page.locator(id("secret-card"));
    await asked.waitFor();
    check("the phone says where to answer, and has no field for it", ((await asked.textContent()) ?? "").endsWith("needs STRIPE_TEST_KEYAnswer this on your computer") && (await asked.locator("input, textarea, button").count()) === 0 && (await page.locator(id("secret-value")).count()) === 0, await asked.textContent());
    check("the lines fit on the phone, and can be touched", (await fits(page)) && (await small(page, 44, ".rows")).length === 0 && (await page.locator(".variable-line").count()) === 3, await small(page, 44, ".rows"));
    await shot(page, "7-phone-value");
    server.add("limits", { kind: "secret_end", rowId: "v1", state: "declined", savedFor: null }, { kind: "command", rowId: "c1", command: "pnpm db:migrate", names: ["DATABASE_URL"], environment: "development", folder: "", state: "waiting" });
    server.tell("limits", { status: "needs_you", waiting: "command" });
    await page.locator(id("command-card")).waitFor();
    check("a command neither", (await page.locator(`${id("command-card")} button`).count()) === 0);
    // So is what goes to GitHub and GitLab
    const item = { app: "github", address: "https://github.com", project: "acme/acme-api", kind: "issue", number: 311 } as const;
    server.add("limits", { kind: "command_end", rowId: "c1", state: "cancelled", exitCode: null, ms: null, hidden: 0 },
      { kind: "user", rowId: "ade-2", text: "Fix this issue", outside: { item, parts: [{ title: "Issue acme-api #311, by mira-k (not a member of the project)", text: "The report never ends." }] } },
      { kind: "proposal", rowId: "p1", what: "request", title: "Ask the database once", text: "Closes #311", to: "", commentId: null, item });
    server.tell("limits", { status: "needs_you", waiting: "proposal" });
    await page.locator(id("proposal-card")).waitFor();
    check("a request for GitHub is sent on the computer", ((await page.locator(id("proposal-card")).textContent()) ?? "").endsWith("Look at it and send it on your computer") && (await page.locator(`${id("proposal-card")} button`).count()) === 0);
    await tap(page, page.locator(id("from-outside")));
    await until("the phone shows what other people wrote", async () => ((await page.locator(".from-outside .outside-parts").textContent()) ?? "").includes("The report never ends."));
    check("and it fits", (await fits(page)) && (await small(page, 44, ".rows")).length === 0, await small(page, 44, ".rows"));
    await shot(page, "7-phone-proposal");
    server.add("limits", { kind: "proposal_end", rowId: "p1", state: "declined", url: null });
    server.tell("limits", { status: "running", waiting: null });
    await until("the card goes", async () => (await page.locator(id("command-card")).count()) === 0);

    // A limit, far enough away to need its day
    server.tell("limits", { status: "done", limit: { until: Date.now() + 3 * 86_400_000, waits: false } });
    await until("the phone says when a limit ends", async () => /^The limit ends at \w{3} \d\d:\d\d$/.test((await page.locator(`${id("limit-strip")} [role="status"]`).textContent().catch(() => "")) ?? ""));
    check("its words and buttons fit", (await fits(page)) && (await small(page, 44, id("limit-strip"))).length === 0 && (await page.locator(`${id("limit-strip")} [role="status"]`).evaluate((e) => e.scrollWidth <= e.clientWidth)), await small(page, 44, id("limit-strip")));
    await shot(page, "10-phone-limit");
    server.tell("limits", { status: "running", limit: null });

    // An agent that works for this one
    const helper = { title: "Write a benchmark", agent: "a", name: "Pretend", model: "Small", session: "helper-1", begins: "b", waits: true, withheld: false, work: null };
    server.add("helper-1", { kind: "user", rowId: "task", text: "Write a benchmark for the orders report", from: "asker" });
    server.tell("helper-1", { title: "Write a benchmark", asker: "limits", status: "needs_you", waiting: "approval" });
    server.add("limits", { kind: "command", rowId: "help", command: "Write a benchmark for the orders report", names: [], environment: "development", folder: "", state: "running", helper });
    await until("the card of the helper is there", async () => ((await page.locator(id("helper-card")).textContent().catch(() => "")) ?? "").includes("Approve"));
    check("the helpers fit on the phone, and can be touched", (await fits(page)) && (await small(page, 44, ".rows")).length === 0 && (await small(page, 44, ".above-composer")).length === 0, [...await small(page, 44, ".rows"), ...await small(page, 44, ".above-composer")]);
    await shot(page, "7-phone-helper");
    await tap(page, id("helper-row-open"));
    await page.locator(id("from-asker")).waitFor();
    await tap(page, id("open-asker"));
    await page.locator(id("helper-card")).waitFor();
    server.tell("helper-1", { status: "done", waiting: null });
    server.add("limits", { kind: "helper", rowId: "help", helper: { ...helper, waits: false, work: { commit: "c", files: 2, added: 30, removed: 1, names: ["src/limits.ts", "src/limits.test.ts"], leftOut: [], more: 0, brought: false } } }, { kind: "command_end", rowId: "help", state: "done", exitCode: null, ms: 65_000, hidden: 0 });
    await tap(page, id("helper-bring"));
    await page.locator(id("helper-brought")).waitFor();
    check("its work can be brought in from the phone", (await page.locator(id("helper-row")).count()) === 0 && (await fits(page)));

    // The phone warns too, but it can't save a secret
    const key = `sk_${"test_"}51MadeUpForThisPhone0001`;
    const prompts = () => server.received.filter((m) => m.type === "prompt");
    const sentBefore = prompts().length;
    await page.fill(id("composer"), `Try it with ${key}`);
    await tap(page, id("send"));
    await page.locator(id("key-warning")).waitFor();
    check("a message with a key waits, and names the service", prompts().length === sentBefore && (await page.locator(id("key-found")).allTextContents()).join() === "Stripe");
    check("there is no way to save it here", (await page.locator(`${id("key-save")}, ${id("key-name")}`).count()) === 0);
    check("its buttons are large enough for a thumb", (await small(page, 44, id("key-warning"))).length === 0, await small(page, 44, id("key-warning")));
    await shot(page, "10-phone-key");
    await tap(page, id("key-back"));
    await until("going back keeps the text", async () => (await page.locator(id("key-warning")).count()) === 0 && (await page.inputValue(id("composer"))).includes(key));
    await tap(page, id("send"));
    await page.locator(id("key-warning")).waitFor();
    await tap(page, id("key-send"));
    await until("it can be sent as it is", async () => prompts().length === sentBefore + 1 && (await page.inputValue(id("composer"))) === "");
    server.tell("limits", { exposed: { files: [{ path: "src/config.ts", names: ["DATABASE_URL"] }], more: 0 } });
    const exposed = page.locator(id("exposed"));
    await exposed.waitFor();
    check("a value in the changes is named, with a button for the changes", ((await exposed.textContent()) ?? "").startsWith("src/config.ts has the value of DATABASE_URL in it") && (await page.locator(id("exposed-changes")).count()) === 1);
    check("it fits, and can be hidden with a thumb", (await fits(page)) && (await small(page, 44, id("exposed"))).length === 0, await small(page, 44, id("exposed")));
    await sleep(300);
    await shot(page, "11-phone-exposed");
    await tap(page, id("exposed-hide"));
    await until("Hide takes it away", async () => (await exposed.count()) === 0);
    check("the phone can attach an image and take a photo", (await page.locator(id("attach")).count()) === 1 && (await page.locator('input[capture="environment"]').count()) === 1);
    // The agent makes its context smaller. From the mockup 44
    const ends = compact(server, "limits", "c-1");
    await until("the chat says that the context gets smaller", async () => /^Compacting context\d+ s$/.test((await page.locator(id("compacting")).textContent()) ?? ""));
    await shot(page, "12-phone-compacting");
    ends({ after: 19_900, summary: SUMMARY });
    await until("and that it did", async () => (await page.locator(id("compaction")).textContent()) === "Context compacted367K → 19.9K tokensShow summary");
    const [said, sizes] = await Promise.all([".done", ".more"].map((part) => page.locator(`${id("compaction")} ${part}`).boundingBox()));
    check("the sizes stand on a line of their own", sizes!.y >= said!.y + said!.height - 1, [said, sizes]);
    check("the button is large enough for a thumb", (await small(page, 44, id("compaction"))).length === 0, await small(page, 44, id("compaction")));
    await shot(page, "13-phone-compacted");
    await tap(page, id("summary-toggle"));
    await until("a touch shows the summary", async () => ((await page.locator(id("summary")).textContent()) ?? "").endsWith("in db/migrations."));
    check("the summary fits", await fits(page));
    await shot(page, "14-phone-summary");
    await tap(page, id("summary-toggle"));
    const thinks = think(server, "limits", "h-1");
    thinks.says(THOUGHT);
    await until("the chat says that the agent thinks", async () => (await page.locator(id("thought")).textContent()) === "Thinking");
    thinks.ends();
    await until("and how long it did", async () => (await page.locator(id("thought")).textContent()) === "Thought for 12 s");
    await tap(page, id("thought"));
    await until("a touch shows what it thought", async () => ((await page.locator(id("thought-text")).textContent()) ?? "").endsWith("while the shop is open."));
    check("the thought fits", await fits(page));
    await shot(page, "15-phone-thought");
    showPage(server, "limits", "h-2", CHART);
    const inside = page.frameLocator(id("agent-page-frame"));
    await until("a page of the agent is in the chat", async () => (await page.locator(id("agent-page-frame")).count()) === 1 && (await inside.locator("h2").count()) === 1);
    check("it has its own styles and the colours of the app", (await inside.locator("h2").evaluate((e) => getComputedStyle(e).fontSize)) === "16px" && (await inside.locator("rect").first().evaluate((e) => getComputedStyle(e).fill)) === "rgb(231, 102, 36)");
    check("it fits the phone", (await fits(page)) && (await inside.locator("body").evaluate((e) => e.scrollWidth <= innerWidth)));
    check("its button is large enough for a thumb", (await small(page, 44, id("agent-page"))).length === 0, await small(page, 44, id("agent-page")));
    await shot(page, "16-phone-page");
    await tap(page, id("agent-page-larger"));
    await until("a touch shows it in the whole window", async () => (await page.locator(`${id("agent-page-viewer")} ${id("agent-page-frame")}`).count()) === 1);
    await shot(page, "17-phone-page-larger");
    await tap(page, id("agent-page-close"));
    await until("and closes it", async () => (await page.locator(id("agent-page-viewer")).count()) === 0);
    const { gaps, duplicates, maxRowsInDom } = await page.evaluate(() => window.__adeBench.stats());
    check("nothing was lost or repeated in the chat", gaps === 0 && duplicates === 0 && maxRowsInDom <= 150, { gaps, duplicates, maxRowsInDom });
  } finally {
    for (const app of windows) await app.close().catch(() => {});
    await door.stop();
    await server.stop();
  }
}

const group = (names: [id: string, name: string][]): Shared => ({
  me: names[0]![0], door: null, removedBy: null,
  machines: names.map(([id, name]) => ({ id, name, lastSeen: 0, client: false, addresses: [], lastChange: null, missing: 0, problem: null, control: false })),
});
/** Three files. The first has a line that is far too long for a phone. */
const patched = (path: string, status: "added" | "changed", lines: string[]): ChangedFile => ({
  path, oldPath: null, status, binary: false, cut: false,
  added: lines.filter((line) => line.startsWith("+")).length, removed: lines.filter((line) => line.startsWith("-")).length,
  patch: [`--- ${status === "added" ? "/dev/null" : `a/${path}`}`, `+++ b/${path}`, ...lines, ""].join("\n"),
});
const DIFF: Changes = {
  git: true, rev: 1, branch: "ade/limit", base: "1a2b3c4", more: 0,
  files: [
    patched("src/routes/checkout.ts", "changed", [
      "@@ -12,3 +12,8 @@ export async function pay", "   const card = await cardOf(request);", "-  return charge(card);",
      "+  // Counts by card and by address, so that one person can't try many cards, and many people can't try one card.",
      "+  const tries = await limit({ key: `${card.id}:${request.address}`, most: 5, within: minutes(10) });",
      "+  if (!tries.left) throw new TooMany(tries.until);", "+  const name = \"evil\u202E\";", "+", "+  return charge(card);", " }",
    ]),
    patched("src/limit.ts", "added", ["@@ -0,0 +1,2 @@", "+export const minutes = (count: number) => count * 60_000;", "+export class TooMany extends Error {}"]),
    patched("test/limit.test.ts", "added", ["@@ -0,0 +1 @@", "+test(\"the sixth try waits\", sixth);"]),
  ],
};

/** New sessions, changes, the other servers, notifications, and no connection. */
async function more(): Promise<void> {
  const [home, other] = [await new FakeServer().start(), await new FakeServer().start()];
  const door = await new PhoneDoor(home, files).start();
  const model: AgentOption[] = [{ id: "model", name: "Model", category: "model", value: "large", choices: [{ value: "large", name: "Large", description: "For hard work", group: null }, { value: "small", name: "Small", description: "", group: null }] }];
  for (const server of [home, other]) {
    server.status = "done";
    server.agents = [{ id: "claude", name: "Claude Code", asks: true }, { id: "codex", name: "Codex" }];
    server.options = model;
    server.folders.clear();
  }
  home.folders.set("/code/acme-api", { git: true, branch: "main", dirty: true, project: "acme-api" });
  home.folders.set("/code/notes", { git: false, branch: null, dirty: false, project: "notes" });
  other.folders.set("/srv/storefront", { git: true, branch: "main", dirty: false, project: "storefront" });
  home.shared = group([["home", "This Mac"], ["h1", "hetzner-1"]]);
  door.far.set("h1", other);
  addTurn(home, "s1", "a", { ask: "Limit how often a card can be tried", work: 12, changed: true, answer: "Each card can be tried five times in ten minutes." });
  home.about.set("s1", { title: "Limit card tries", project: "acme-api", status: "done", changes: { files: 3, added: 9, removed: 1, rev: 1 } });
  home.changes.set("s1", DIFF);
  addTurn(other, "s1", "b", { ask: "Add a page for returns", work: 20, answer: "The page is there." });
  other.about.set("s1", { title: "Page for returns", project: "storefront", status: "needs_you" });
  let app: ElectronApplication | undefined;
  try {
    const main = await phone("phone-more", door.address, ANDROID, () => {
      // No test may reach a push service. This stands for the browser's side, and survives a new page.
      const w = window as any;
      const state = (): string | null => sessionStorage.getItem("test:push");
      const made = (key: string) => ({
        endpoint: `https://fcm.googleapis.com/fcm/send/${key.slice(0, 8)}`, options: { applicationServerKey: Uint8Array.from(JSON.parse(`[${key}]`) as number[]).buffer },
        toJSON() { return { endpoint: this.endpoint, keys: { p256dh: "p", auth: "a" } }; },
        unsubscribe: async () => { sessionStorage.removeItem("test:push"); return true; },
      });
      w.permission = sessionStorage.getItem("test:permission") ?? "default";
      Object.defineProperty(Notification, "permission", { get: () => w.permission });
      Notification.requestPermission = async () => { w.permission = w.answer ?? "granted"; sessionStorage.setItem("test:permission", w.permission); return w.permission; };
      PushManager.prototype.getSubscription = async () => (state() === null ? null : (made(state()!) as unknown as PushSubscription));
      PushManager.prototype.subscribe = async (wanted) => {
        const key = [...new Uint8Array(wanted!.applicationServerKey as ArrayBuffer)].join();
        sessionStorage.setItem("test:push", key);
        return made(key) as unknown as PushSubscription;
      };
      // The app waits 30 seconds before it lets go of the connection.
      const later = window.setTimeout.bind(window) as (...args: any[]) => number;
      window.setTimeout = ((work: () => void, ms: number, ...rest: unknown[]) => later(work, ms === 30_000 ? 100 : ms, ...rest)) as typeof setTimeout;
    });
    app = main.app;
    const { page } = main;
    const text = async (what: string) => (await page.locator(id(what)).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";

    // Notifications, right after the code
    await page.fill(id("code"), door.newCode().code);
    await tap(page, id("connect"));
    await page.locator(id("notify-screen")).waitFor();
    check("after the code, it asks about notifications and shows one", (await text("notify-screen")).includes("needs your approval") && (await fits(page)));
    check("nothing is asked of the browser before a touch", (await page.evaluate(() => Notification.permission)) === "default" && door.push.size === 0);
    await shot(page, "20-phone-notify");
    await tap(page, id("notify-on"));
    await page.locator(id("sessions")).waitFor();
    await until("the server has the address of this browser", async () => [...door.push.values()][0]?.endpoint.startsWith("https://fcm.googleapis.com/") === true);
    await connected(page);
    await until("the server hears that someone looks", async () => home.received.some((m) => m.type === "watching" && m.on));
    if (await page.locator(id("offer-close")).count()) await tap(page, id("offer-close"));

    // Sessions of two servers
    const far = `[data-testid="session-h1~s1"]`;
    await page.locator(far).waitFor();
    check("sessions of both servers are in the list", (await page.locator(".session").count()) === 2);
    await until("the saved files are in place", () => page.evaluate(async () => (await navigator.serviceWorker.ready).active?.state === "activated" && navigator.serviceWorker.controller !== null));
    await shot(page, "21-phone-two-servers");
    await tap(page, far);
    await until("a session of the other server opens", async () => (await text("chat")).includes("The page is there."));
    check("its header names the server", (await page.locator(".chat > header").textContent())!.includes("hetzner-1"));
    await page.fill(id("composer"), "Thanks");
    await tap(page, id("send"));
    await until("a message reaches the other server", async () => other.received.some((m) => m.type === "prompt" && m.text === "Thanks"));
    check("and not this one", !home.received.some((m) => m.type === "prompt"));
    await until("the phone keeps the chat", async () => (await saved(page)).includes("The page is there."));
    door.far.set("h1", "silent");
    other.drop();
    await until("without the other server, its session says so", async () => (await page.locator(".chat > header").textContent())!.includes("reconnecting"));
    await page.reload();
    await until("an app that opens then says it too", async () => (await text("freshness")).includes("hetzner-1 is offline"), 30_000);
    await until("its chat can still be read", async () => (await text("chat")).includes("The page is there."));
    await shot(page, "22-phone-server-away");
    door.far.set("h1", other);
    await visibility(page, "hidden");
    await visibility(page, "visible");
    await until("it comes back by itself", async () => (await page.locator(id("freshness")).count()) === 0, 30_000);
    await tap(page, id("back"));

    // A disk that is almost full
    const disk = (level: "warning" | "urgent", free: number): Problem => ({ id: "disk:data", kind: "disk", level, since: 5, free, total: 80e9, holds: ["data", "copies"] });
    const sign = () => page.locator(id("problems-open")).getAttribute("aria-label", { timeout: 2_000 }).catch(() => "");
    check("without a problem there is no sign", (await page.locator(id("problems-open")).count()) === 0);
    other.space = { count: 4, bytes: 18.4e9 };
    other.send({ type: "problems", problems: [disk("warning", 3.2e9)] });
    await until("the sign names the other server", async () => (await sign()) === "hetzner-1 is almost out of disk space");
    const counted = () => home.requests.filter((request) => request.includes("/copies/space")).join();
    check("the copies are not counted for that", counted() === "", counted());
    await shot(page, "36-phone-problem-sign");
    await tap(page, id("problems-open"));
    await until("the card says how much space its copies use", async () => (await text("problem-space")) === "18 GB");
    const cardText = await text("problem");
    check("only that server counted them", counted() === "phone GET /far/h1/copies/space", counted());
    check("it has the words of the computer, and says where copies can be deleted", ["3.2 GB left. Agents fail once it is full.", "You can delete copies in ADE on a computer, in Servers."].every((words) => cardText.includes(words)) && (await page.locator(id("problem-copies")).count()) === 0, cardText);
    check("the card fits and can be touched", (await fits(page)) && (await small(page, 44, id("problems-dialog"))).length === 0, await small(page, 44, id("problems-dialog")));
    await shot(page, "37-phone-problem");
    await tap(page, id("problem-dismiss"));
    check("the ways to dismiss can be touched, too", (await page.locator(id("problem-way")).count()) === 3 && (await small(page, 44, id("problems-dialog"))).length === 0, await small(page, 44, id("problems-dialog")));
    await shot(page, "38-phone-problem-dismiss");
    await tap(page, `${id("problem-way")}[data-value="clears"]`);
    await until("a dismissed one is gone", async () => (await page.locator(id("problems-open")).count()) === 0 && (await page.locator(id("problems-dialog")).count()) === 0);
    other.send({ type: "problems", problems: [disk("urgent", 0.6e9)] });
    await until("when it gets worse, it is back", async () => (await sign()) === "hetzner-1 has almost no disk space left");
    check("but nothing opens by itself", (await page.locator(id("problems-dialog")).count()) === 0);
    other.send({ type: "problems", problems: [] });
    await until("with enough space it goes by itself", async () => (await page.locator(id("problems-open")).count()) === 0);

    // Changes
    await tap(page, id("session-s1"));
    await page.locator(id("more")).waitFor();
    check("after changed files, the field asks for more", (await page.locator(id("composer")).getAttribute("placeholder")) === "Ask for changes");
    await page.fill(id("composer"), "Not sent yet");
    await tap(page, id("more"));
    check("the menu has the counts", (await text("see-all-changes")).includes("+9"));
    check("its buttons are large enough", (await small(page, 48, ".popover")).length === 0 && (await small(page, 44, ".chat > header")).length === 0, await small(page, 48, ".popover"));
    await shot(page, "23-phone-chat-header");
    await tap(page, id("see-all-changes"));
    await until("the changes open at the first file", async () => (await text("file-list")).includes("File 1 of 3"));
    check("a long line wraps, and nothing is wider than the phone", await page.locator(id("file-lines")).evaluate((e) => e.scrollWidth <= e.clientWidth && [...e.querySelectorAll<HTMLElement>(".line.add")].some((line) => line.offsetHeight > 30)));
    check("added and removed lines are there, with their numbers", (await page.locator(`${id("file-lines")} .line.add`).count()) === 6 && (await page.locator(`${id("file-lines")} .line.del`).count()) === 1);
    check("hidden characters are visible", (await text("file-lines")).includes("<U+202E>"));
    check("every button is large enough", (await small(page, 44, id("changes"))).length === 0, await small(page, 44, id("changes")));
    check("the chat under it can't be used", await page.locator(id("chat")).evaluate((e) => (e as HTMLElement).inert));
    await shot(page, "24-phone-changes");
    check("there is nothing before the first file", await page.locator(id("file-previous")).isDisabled());
    await tap(page, id("file-next"));
    await until("Next opens the next file", async () => (await text("file-list")).includes("File 2 of 3"));
    await tap(page, id("file-list"));
    await page.locator(id("file-choice")).first().waitFor();
    check("the list has every file", (await page.locator(id("file-choice")).count()) === 3);
    await shot(page, "25-phone-files");
    await tap(page, page.locator(id("file-choice")).nth(2));
    await until("a touch in the list opens a file", async () => (await text("file-list")).includes("File 3 of 3"));
    await main.size(...UNFOLDED);
    await sleep(200);
    check("unfolded, it still fits", await fits(page));
    await shot(page, "26-unfolded-changes");
    await main.size(ANDROID.width, ANDROID.height);
    await page.evaluate(() => history.back());
    await until("back leads to the chat", async () => (await page.locator(id("changes")).count()) === 0 && (await page.inputValue(id("composer"))) === "Not sent yet");
    await inMenu(page, "see-all-changes");
    await until("it remembers the file", async () => (await text("file-list")).includes("File 3 of 3"));
    await tap(page, id("changes-back"));
    await page.fill(id("composer"), "");

    // Snoozing one
    home.tell("s1", { snoozed: null });
    await inMenu(page, "snooze");
    await page.locator(id("snooze-dialog")).waitFor();
    check("the choices fit", (await fits(page)) && (await small(page, 44, id("snooze-dialog"))).length === 0, await small(page, 44, id("snooze-dialog")));
    await shot(page, "27-phone-snooze");
    await tap(page, `${id("snooze-choice")}[data-value="tomorrow"]`);
    await until("a phone can snooze a session", async () => home.about.get("s1")?.snoozed != null && (await page.locator(id("snooze-strip")).count()) === 1);
    await shot(page, "28-phone-snoozed");
    await tap(page, id("back"));
    await page.locator(id("group-snoozed")).waitFor();
    await tap(page, `${id("group-snoozed")} .group-title`);
    await tap(page, id("session-s1"));
    await tap(page, id("wake"));
    await until("and wake it", async () => home.about.get("s1")?.snoozed === null);

    // Settling one
    await inMenu(page, "settle");
    await until("a phone can settle a session", async () => home.about.get("s1")?.settled === true);
    await tap(page, id("back"));
    await page.locator(id("group-settled")).waitFor();
    check("what is settled is folded away", (await page.locator(id("session-s1")).count()) === 0);
    await tap(page, id("search-open"));
    await page.keyboard.type("card tries");
    await until("and a search finds it", async () => (await page.locator(".session").count()) === 1 && (await page.locator(id("session-s1")).count()) === 1);
    await shot(page, "24-phone-search");
    await tap(page, id("session-s1"));
    await inMenu(page, "settle");
    await until("it can be taken out again", async () => home.about.get("s1")?.settled === false);
    await tap(page, id("back"));
    await until("the search is still there", async () => (await page.inputValue(id("search-sessions"))) === "card tries");
    await tap(page, id("search-close"));

    // A new session
    const setup = { id: "0123456789abcdef", by: "m", at: 1, name: "Nightly check", server: null, project: { name: "storefront", path: "/srv/storefront", machine: "m", roots: [], inside: "" }, agent: { id: "claude", name: "Claude Code" }, options: { model: "small" }, model: "Small", worktree: true, permission: "edits" as const, text: "Look at what CI found", apps: [{ id: "a", app: "GitHub", account: "work", place: "p" }], variables: ["DATABASE_URL"] };
    home.setups = [setup];
    home.foundSetup = { folder: "/code/acme-api", agent: "claude", apps: [], appNames: [], missing: [{ what: "app", words: "GitHub (work) is not connected here" }, { what: "variable", words: "The variable DATABASE_URL has no value here" }] };
    other.foundSetup = { folder: "/srv/storefront", agent: "claude", apps: ["7"], appNames: ["GitHub (work)"], missing: [] };
    await tap(page, id("new"));
    await page.locator(id("new-session")).waitFor();
    await until("the project is chosen already", async () => (await text("pick-project")).includes("acme-api") && (await text("pick-project")).includes("New branch from main"));
    check("nothing starts without a task", await page.locator(id("new-session-start")).isDisabled());
    check("it says that open changes stay behind", (await page.locator(id("left-behind")).count()) === 1);
    await until("the model is there", async () => (await text("pick-agent")).includes("Claude Code") || (await text("pick-agent")).includes("Choose"));
    if ((await text("pick-agent")).includes("Choose")) {
      await tap(page, id("pick-agent"));
      await tap(page, `${id("pick-choice")}[data-value="claude"]`);
    }
    await until("the model of the agent is there", async () => (await text("pick-model")).includes("Large"));
    await page.fill(id("new-session-text"), "Write a test for the returns page");
    check("every button is large enough here", (await small(page, 44, id("new-session"))).length === 0, await small(page, 44, id("new-session")));
    check("everything fits", await fits(page));
    await shot(page, "27-phone-new-session");
    await tap(page, id("pick-project"));
    await page.locator(id("pick-choice")).first().waitFor();
    await shot(page, "28-phone-pick-project");
    await tap(page, `${id("pick-choice")}[data-value="/code/notes"]`);
    await until("a folder without Git says what that means", async () => (await text("pick-project")).includes("doesn't use Git"));
    await tap(page, id("pick-server"));
    await tap(page, `${id("pick-choice")}[data-value="h1"]`);
    await until("another server has its own projects", async () => (await text("pick-project")).includes("storefront"));
    await until("its agent can be chosen", async () => page.locator(id("pick-agent")).isEnabled());
    if ((await text("pick-agent")).includes("Choose")) {
      await tap(page, id("pick-agent"));
      await tap(page, `${id("pick-choice")}[data-value="claude"]`);
    }
    await until("and its models", async () => (await text("pick-model")).includes("Large"));
    await tap(page, id("pick-model"));
    await tap(page, page.locator(`${id("dialog-pick")} [role="menuitemradio"], .picks .menu-items button`).filter({ hasText: "Small" }).first());
    await until("the model changes", async () => (await text("pick-model")).includes("Small"));
    await tap(page, id("new-session-close"));
    await until("closing leads to the list", async () => (await page.locator(id("new-session")).count()) === 0);
    await tap(page, id("new"));
    check("the text is still there", (await page.inputValue(id("new-session-text"))) === "Write a test for the returns page");
    await main.size(...UNFOLDED);
    await sleep(200);
    check("unfolded, the form fits", await fits(page));
    await shot(page, "29-unfolded-new-session");
    await main.size(ANDROID.width, 560);
    await sleep(200);
    check("with the keyboard, Start is in view", await page.locator(id("new-session-start")).evaluate((e) => e.getBoundingClientRect().bottom <= innerHeight));
    await main.size(ANDROID.width, ANDROID.height);
    await page.locator(`${id("new-session-start")}:not([disabled])`).waitFor();
    await tap(page, id("new-session-start"));
    await until("the session opens", async () => (await page.locator(id("chat")).count()) === 1 && (await text("chat")).includes("Write a test for the returns page"));
    const made = other.created[0];
    check("the other server got the whole wish", other.created.length === 1 && home.created.length === 0 && made?.folder === "/srv/storefront" && made.worktree === true && made.agent === "claude" && made.options?.model === "small", made);
    await tap(page, id("back"));
    await tap(page, id("new"));
    await tap(page, id("pick-setup"));
    await tap(page, `${id("pick-choice")}[data-value="${setup.id}"]`);
    await until("a setup fills the form", async () => (await page.inputValue(id("new-session-text"))) === setup.text && (await text("pick-permission")).includes("Edit files without asking") && (await text("setup-apps")).includes("GitHub (work)"));
    await shot(page, "29-phone-setup");
    await tap(page, id("pick-server"));
    await tap(page, `${id("pick-choice")}[data-value=""]`);
    await until("another server says what it has not", async () => (await page.locator(`${id("setup-missing")} li`).count()) === 2);
    check("and nothing starts", await page.locator(id("new-session-start")).isDisabled());
    check("the form with a setup fits", (await fits(page)) && (await small(page, 44, id("new-session"))).length === 0, await small(page, 44, id("new-session")));
    await shot(page, "29-phone-setup-missing");
    await tap(page, id("pick-server"));
    await tap(page, `${id("pick-choice")}[data-value="h1"]`);
    await page.locator(`${id("new-session-start")}:not([disabled])`).waitFor();
    await tap(page, id("new-session-start"));
    await until("a session starts from it", async () => other.created.length === 2);
    const second = other.created[1]!;
    check("with everything of the setup", "permission" in second && second.permission === "edits" && second.setup === "Nightly check" && second.apps?.[0] === "7" && second.variables[0] === "DATABASE_URL" && second.options?.model === "small", second);
    await page.locator(id("permission-strip")).waitFor();
    check("the strip fits and can be touched", (await small(page, 44, ".above-composer")).length === 0, await small(page, 44, ".above-composer"));
    await tap(page, id("ask-again"));
    await until("the phone ends the permission", async () => (await page.locator(id("permission-strip")).count()) === 0);
    await tap(page, id("back"));
    await until("back leads to the list, not to the form", async () => (await page.locator(id("sessions")).count()) === 1 && (await page.locator(id("new-session")).count()) === 0);

    // From a notification
    await page.evaluate(() => navigator.serviceWorker.dispatchEvent(new MessageEvent("message", { data: { open: "h1~s1" } })));
    await until("a touched notification opens its session", async () => (await text("chat")).includes("The page is there."));
    await page.evaluate(() => navigator.serviceWorker.dispatchEvent(new MessageEvent("message", { data: { open: "gone~s1" } })));
    await sleep(100);
    check("one of a server that is gone changes nothing", (await text("chat")).includes("The page is there."));
    await page.goto(`${door.address}/#open=s1`);
    await page.reload();
    await until("one opens the app at its session too", async () => (await text("chat")).includes("five times in ten minutes"));
    check("the address is clean again", (await page.evaluate(() => location.hash)) === "");
    await tap(page, id("back")).catch(() => {});

    // Without a connection
    await sleep(2_300);
    door.wire.reachable = false;
    await page.goto(`${door.address}/`);
    await until("the app opens without the computer", async () => (await page.locator(".session").count()) >= 2);
    await until("it says what is wrong", async () => (await text("freshness")).includes("Can't reach"), 30_000);
    await shot(page, "30-phone-no-connection");
    await tap(page, id("session-s1"));
    await until("a saved chat can be read", async () => (await text("chat")).includes("five times in ten minutes"));
    await inMenu(page, "see-all-changes");
    await until("changes say that they can't load", async () => (await text("changes")).includes("could not be loaded"), 30_000);
    await tap(page, id("changes-back"));
    door.wire.reachable = true;
    await visibility(page, "hidden");
    await visibility(page, "visible");
    await connected(page);

    // A new version
    door.replaceFile("/sw.js", (text) => text.replace(/const VERSION = "/, '$&newer-'));
    door.replaceFile("/index.html", (text) => text.replace("<body", '<body data-newer="yes"'));
    const newer = () => page.evaluate(() => document.body.dataset.newer === "yes").catch(() => false);
    await page.fill(id("composer"), "Half a thought");
    await visibility(page, "hidden");
    await visibility(page, "visible");
    await until("the new version is loaded", () => page.evaluate(async () => (await navigator.serviceWorker.getRegistration())?.waiting != null));
    await visibility(page, "hidden");
    await until("the phone lets go of the connection", async () => door.connections === 0);
    check("it takes nothing away that is not sent", !(await newer()) && (await page.inputValue(id("composer"))) === "Half a thought");
    await visibility(page, "visible");
    await connected(page);
    await page.fill(id("composer"), "");
    check("nor does it change under a finger", !(await newer()));
    await visibility(page, "hidden");
    await until("it comes while nobody looks", newer);
    await until("and opens where the user was", async () => (await text("chat")).includes("five times in ten minutes"));
    check("the old files are gone", (await page.evaluate(() => caches.keys())).length === 1);
    await visibility(page, "visible");
    await connected(page);
    check("only files of the app are kept", await page.evaluate(async () => {
      const paths = (await (await caches.open((await caches.keys())[0]!)).keys()).map(({ url }) => new URL(url).pathname);
      return paths.length > 3 && paths.every((path) => /^\/[\w.-]+\.(html|js|css|png|webmanifest|svg)$/.test(path));
    }));

    // Off and on again
    await tap(page, id("back")).catch(() => {});
    await tap(page, id("menu"));
    check("the menu says that they are on", (await text("notify-state")).startsWith("On."));
    await shot(page, "31-phone-menu");
    await tap(page, id("notify-turn"));
    await until("turning off deletes the address", async () => door.push.size === 0 && (await text("notify-state")).startsWith("Off."));
    await tap(page, id("notify-turn"));
    await until("and on again", async () => door.push.size === 1 && (await text("notify-state")).startsWith("On."));
    door.pushKey = Buffer.from([4, ...Array<number>(64).fill(9)]).toString("base64url");
    const before = [...door.push.values()][0]!.endpoint;
    await page.reload();
    await until("a new key of the server gets a new address", async () => { const now = [...door.push.values()][0]?.endpoint; return now !== undefined && now !== before; }).catch(() => {});
    door.remove(door.phones[0]!.id);
    await until("a removed phone shows the code screen", async () => (await step(page)) === "code");
    await until("nothing of the other server is left", async () => !/returns|storefront|hetzner-1/.test(await saved(page))).catch(async (error: Error) => { throw new Error(`${error.message}: ${/.{0,300}(?:returns|storefront|hetzner-1).{0,100}/.exec(await saved(page))?.[0]}`); });
    check("the browser's address is gone too", (await page.evaluate(() => sessionStorage.getItem("test:push"))) === null);
  } finally {
    await app?.close().catch(() => {});
    await door.stop();
    await other.stop();
    await home.stop();
  }
}

async function server(): Promise<void> {
  const daemon = built("ade-daemon");
  const pretend = built("examples/fake_agent");
  const work = join(folder, "demo-project");
  mkdirSync(work);
  const git = (...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", ...args], { cwd: work });
  git("init", "--quiet", "--initial-branch", "main");
  git("commit", "--quiet", "--allow-empty", "--message", "Start");
  const agents = join(folder, "agents.json");
  writeFileSync(agents, JSON.stringify({ pretend: { name: "Pretend agent", command: pretend, args: [], askMode: "ask" } }));
  let phonePort = 0;
  const wire = new Wire(() => phonePort);
  const address = `http://localhost:${await wire.listen()}`;
  const windows: ElectronApplication[] = [];
  let child: ChildProcess | undefined;
  let output = "";
  try {
    const data = join(folder, "data");
    execFileSync(daemon, ["seed", "--data", data, "--sessions", "8", "--events", "20000"], { stdio: ["ignore", "ignore", "inherit"] });
    child = spawn(daemon, ["--port", "0", "--data", data, "--agents", agents, "--phone-port", "0", "--phone-origin", address, "--phone-files", files], { stdio: ["ignore", "pipe", "pipe"] });
    child.stderr!.on("data", (part) => (output += part));
    const ready = await new Promise<{ port: number; phonePort: number; token: string }>((done, failed) => {
      createInterface({ input: child!.stdout! }).once("line", (line) => done(JSON.parse(line)));
      child!.once("exit", (status) => failed(new Error(`the server stopped (${status}) ${output}`)));
    });
    phonePort = ready.phonePort;
    const url = `http://127.0.0.1:${ready.port}`;
    const headers = { Authorization: `Bearer ${ready.token}`, "Content-Type": "application/json" };
    const ask = async (method: string, path: string, body?: object) => (await fetch(url + path, { method, headers, ...(body ? { body: JSON.stringify(body) } : {}) })).json() as Promise<any>;

    const desktop = await launch({ ADE_URL: url, ADE_TOKEN: ready.token, ADE_USER_DATA: join(folder, "desktop-2") });
    windows.push(desktop.app);
    await desktop.page.click(id("rail-settings"));
    await desktop.page.click(id("open-phones"));
    await desktop.page.click(id("phone-code-new"));
    await desktop.page.locator(id("phone-code")).waitFor();
    const code = (await desktop.page.locator(id("phone-code")).textContent())!;
    const { page, app } = await phone("phone-3", address, ANDROID);
    windows.push(app);
    page.on("console", (m) => (output += m.text()));
    await page.locator(id("code-screen")).waitFor();
    await page.fill(id("code"), "AAAAAA");
    await tap(page, id("connect"));
    await until("the real server explains a wrong code", async () => ((await page.locator(id("code-problem")).textContent()) ?? "") !== "");
    await page.fill(id("code"), code);
    await tap(page, id("connect"));
    await connected(page);
    await until("the computer sees the phone", async () => (await desktop.page.locator(id("phone")).count()) === 1);
    await tap(page, id("offer-close"));
    check("the content security policy lets the app work", !output.includes("Content Security Policy"), output);

    // From an approval to its answer
    const { session } = await ask("POST", "/sessions", { agent: "pretend", folder: work, text: "ask" });
    await tap(page, `${id("group-needs_you")} ${id(`session-${session.id}`)}`);
    const first = page.locator('.card[data-state="open"] [data-option-kind="allow_once"]').first();
    await first.waitFor();
    await sleep(800);
    await shot(page, "approval");
    await pick(first);
    await until("the agent goes on after the answer", async () => (await page.locator('.card[data-state="answered"]').count()) === 1);
    await turnEnds(page, "the turn ends");
    // What to do instead
    await page.fill(id("composer"), "ask");
    await tap(page, id("send"));
    await page.locator(CARD).waitFor();
    await page.fill(id("composer"), "hello");
    await page.locator(id("instead")).waitFor();
    await tap(page, id("send"));
    await until("the agent reads the text, and then hears the no", async () => /Read: hello\s*Answer: reject/.test((await page.locator(".row.text").last().textContent()) ?? ""));
    const asks = ((await ask("GET", `/sessions/${session.id}/rows?limit=200`)) as { rows: Row[] }).rows.filter((row) => row.type === "ask").map((row) => row.type === "ask" && row.answer);
    check("the first one was allowed, and the second one refused", asks.join() === "allow-once,reject", asks);
    await turnEnds(page, "the turn ends after that");
    // A question
    await page.fill(id("composer"), "question-one");
    await tap(page, id("send"));
    await page.locator(id("question")).waitFor();
    check("the question is large enough to touch", (await small(page, 44, id("question"))).length === 0 && (await fits(page)), await small(page, 44, id("question")));
    check("it does not open the keyboard", !(await page.evaluate(() => document.activeElement?.closest('[data-testid="question"]') != null)));
    // A touch right after the card appears was meant for something else.
    await sleep(600);
    await tap(page, `${id("question-option")}[data-value="Replace it"]`);
    check("a touch chooses an answer", await page.locator(`${id("question-option")}[data-value="Replace it"] input`).isChecked());
    await shot(page, "question");
    await page.locator(`${id("question-submit")}:not([aria-disabled])`).waitFor();
    await tap(page, id("question-submit"));
    await until("the answer reaches the agent", async () => ((await page.locator(".row.text").last().textContent()) ?? "").includes('"question_0":"Replace it"'));
    await turnEnds(page, "the turn ends after the answer");
    await page.fill(id("composer"), "question-one");
    await tap(page, id("send"));
    await page.locator(id("question")).waitFor();
    await until("the field takes an own answer", async () => (await page.locator(id("composer")).getAttribute("placeholder")) === "Or type your own answer");
    await page.fill(id("composer"), "Ask the team first");
    await tap(page, id("send"));
    await until("an own answer reaches the agent", async () => ((await page.locator(".row.text").last().textContent()) ?? "").includes('"question_0_custom":"Ask the team first"'));
    check("and the field is empty", (await page.inputValue(id("composer"))) === "");
    await turnEnds(page, "the turn ends after the own answer");
    await page.fill(id("composer"), "hello");
    await tap(page, id("send"));
    await until("the agent answers the phone's message", async () => ((await page.locator(".row.text").last().textContent()) ?? "").includes("Olá, 日本 👋"));
    // Until then the buttons can move, and a touch would miss.
    await turnEnds(page, "this turn ends, too");

    // Drops, while an agent writes
    await page.fill(id("composer"), "slow");
    await tap(page, id("send"));
    // A message that a cut stops on its way stays in the composer, and nobody sends it again by itself.
    await until("the server has the message before the first drop", async () => (await page.inputValue(id("composer"))) === "");
    for (let i = 0; i < 100; i++) {
      wire.cut();
      await sleep(30 + (i * 37) % 170);
    }
    await connected(page);
    await tap(page, id("stop")).catch(() => {});
    await turnEnds(page, "the turn ends after the drops", 30_000);
    await sleep(500);
    const stats = await page.evaluate(() => window.__adeBench.stats());
    check("100 drops lose and repeat nothing", stats.gaps === 0 && stats.duplicates === 0 && stats.reconnects > 20, stats);
    const { rows } = (await ask("GET", `/sessions/${session.id}/rows?limit=200`)) as { rows: Row[] };
    const drawn = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>(".row.user")].map((r) => r.textContent));
    const sent = rows.filter((r) => r.type === "user").map((r) => (r as { text: string }).text);
    check("the server has every message once", sent.join() === "ask,ask,hello,question-one,question-one,hello,slow", sent);
    // The list only draws rows near the screen, so the first ones can be missing here.
    check("the page shows the same at the end", drawn.length > 1 && drawn.join() === sent.slice(-drawn.length).join(), drawn);

    // A session that the phone starts
    await tap(page, id("back"));
    await tap(page, id("new"));
    await until("the real server offers the project that has a session", async () => ((await page.locator(id("pick-project")).textContent()) ?? "").includes("demo-projectNew branch from main"));
    await until("and its only agent", async () => ((await page.locator(id("pick-agent")).textContent()) ?? "").includes("Pretend agent"));
    await page.fill(id("new-session-text"), "write notes.txt first");
    await page.locator(`${id("new-session-start")}:not([disabled])`).waitFor();
    await tap(page, id("new-session-start"));
    await until("the agent works in a copy of its own", async () => ((await page.locator(".row.text").last().textContent({ timeout: 200 }).catch(() => "")) ?? "").includes("The file is written."));
    await until("the session has changes", async () => (await page.locator(id("more")).count()) === 1 && (await page.locator(id("stop")).count()) === 0);
    await inMenu(page, "see-all-changes");
    await until("the phone shows the new file", async () => ((await page.locator(`${id("file-lines")} .line.add`).first().textContent({ timeout: 200 }).catch(() => "")) ?? "").endsWith("first"));
    const started = ((await ask("GET", "/sessions")) as { sessions: { title: string; worktree: boolean; folder: string }[] }).sessions.find(({ title }) => title.startsWith("write"));
    check("the folder itself has nothing new", started?.worktree === true && started.folder !== work && !readdirSync(work).includes("notes.txt"), started);
    check("the real server hands out its key for notifications", (await page.evaluate(async () => (await (await fetch("/push")).json()) as { key: string; on: boolean })).key.length === 87);
    await tap(page, id("changes-back"));
    await until("the chat is back", async () => (await page.locator(id("changes")).count()) === 0);

    // A long session
    await tap(page, id("back"));
    await tap(page, id("session-s1"));
    await until("a long session opens at its end", async () => (await page.locator(`${id("row")}:not([aria-busy])`).count()) > 5);
    await page.evaluate(() => window.__adeBench.scrollToIndex(1_000));
    await until("and older rows load", async () => (await page.locator(`${id("row")}[data-index="1000"]:not([aria-busy])`).count()) === 1);
    await tap(page, id("back"));
    await shot(page, "sessions");

    // Removing
    await desktop.page.locator(id("phone-remove")).first().click();
    await desktop.page.click(id("phone-remove-sure"));
    await until("a removed phone shows the code screen", async () => (await step(page)) === "code", 1_500);
    await until("the list is empty", async () => (await desktop.page.locator(id("phones-none")).count()) === 1);
    await sleep(300);
    check("its saved sessions are gone", !/ade:phone|"rows"/.test(await saved(page)));

    for (const app of windows.splice(0)) await app.close();
    const gone = new Promise((done) => child!.once("exit", done));
    child.kill("SIGTERM");
    await gone;
    child = undefined;
    for (const name of readdirSync(data, { recursive: true, withFileTypes: true })) if (name.isFile()) output += readFileSync(join(name.parentPath, name.name)).toString("latin1");
    check("the code is in no log and no file", !output.includes(code));
  } finally {
    for (const app of windows) await app.close().catch(() => {});
    child?.kill();
    await wire.close();
  }
}

for (const [name, part] of Object.entries({ page, chat, more, server })) {
  if (only && only !== name) continue;
  await part().catch((error: unknown) => check(`the part "${name}" finished`, false, String(error)));
}
rmSync(folder, { recursive: true, force: true });
finish();
