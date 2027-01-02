// Runs the built app against the real server and checks what the contract promises.
// Usage: pnpm build && pnpm smoke [--target <cargo target folder>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { _electron, type ElectronApplication, type Page } from "playwright-core";

type Stats = {
  rowsInDom: number; maxRowsInDom: number; gaps: number; duplicates: number; lastSeq: Record<string, number>;
  maxCommitsPerFrame: number; otherRowRenders: number; connected: boolean; reconnects: number;
};
declare global {
  interface Window {
    ade: { connection: () => Promise<{ url: string; token: string }>; openLink: (address: string) => Promise<boolean>; pagePart: (sessionId: string) => Promise<string> };
    __adeBench: { stats: () => Stats; resetStats: () => void; scrollToIndex: (index: number) => void };
    seen: any;
  }
}

const root = resolve(import.meta.dirname, "../../..");
const targetAt = process.argv.indexOf("--target");
const target = targetAt > 0 ? resolve(process.argv[targetAt + 1]!) : join(root, "target");
const daemon = ["release", "debug"].map((kind) => join(target, kind, "ade-daemon")).find(existsSync);
if (!daemon) throw new Error("Build the server first: cargo build --release");
const shotsAt = process.argv.indexOf("--shots");
const shots = shotsAt > 0 ? resolve(process.argv[shotsAt + 1]!) : undefined;
if (shots) mkdirSync(shots, { recursive: true });

const folder = mkdtempSync(join(tmpdir(), "ade-smoke-"));
const data = join(folder, "data");
let failures = 0;
function check(name: string, ok: boolean, detail: unknown = ""): void {
  if (!ok) failures++;
  console.log(`${ok ? "ok  " : "FAIL"} ${name} ${typeof detail === "string" ? detail : JSON.stringify(detail)}`);
}
const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));

/** The first run has a suite of its own. */
mkdirSync(join(folder, "user"));
writeFileSync(join(folder, "user/computer.json"), JSON.stringify({ role: "server", step: "done" }));

async function launch(): Promise<{ app: ElectronApplication; page: Page }> {
  const electron = (await import("electron")).default as unknown as string;
  const { ADE_URL, ADE_TOKEN, ADE_AGENTS, ADE_WINDOW, ...env } = process.env;
  const app = await _electron.launch({
    executablePath: electron, args: [join(root, "apps/desktop")],
    env: { ...(env as Record<string, string>), ADE_BENCH: "1", ADE_MARKET_TEST: "http://127.0.0.1:1", ...(process.platform === "linux" ? {} : { ADE_WINDOW: "hidden" }), ADE_DAEMON: daemon!, ADE_DATA: data, ADE_USER_DATA: join(folder, "user"), ADE_WORKTREES: join(folder, "worktrees") },
  });
  const page = await app.firstWindow();
  page.on("console", (m) => { if (m.type() === "error" || m.type() === "warning") console.log(`     page: ${m.text().slice(0, 300)}`); });
  page.on("pageerror", (e) => check("no page errors", false, String(e)));
  await page.waitForFunction(() => window.__adeBench?.stats().connected, null, { timeout: 15_000 });
  return { app, page };
}
const stats = (page: Page) => page.evaluate(() => window.__adeBench.stats());
const marks = (page: Page) => page.evaluate(() =>
  performance.getEntriesByType("mark").filter((m) => m.name.startsWith("ade:")).map((m) => ({ name: m.name, at: Math.round(m.startTime), ...(m as PerformanceMark).detail })));
const post = (page: Page, path: string, body?: object) => page.evaluate(async ([path, body]) => {
  const { url, token } = await window.ade.connection();
  const r = await fetch(url + path, { method: "POST", headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, body: body ? JSON.stringify(body) : null });
  if (!r.ok) throw new Error(`${path}: ${r.status}`);
  return r.json().catch(() => null);
}, [path, body] as const);
const shot = async (page: Page, name: string) => { if (shots) await page.screenshot({ path: join(shots, `${name}.png`) }); };
/** The rows in view: index, distance from the top edge, and whether the content is there. */
const inView = (page: Page) => page.evaluate(() => {
  const t = document.querySelector('[data-testid="transcript"]')!.getBoundingClientRect();
  return [...document.querySelectorAll<HTMLElement>('[data-testid="row"]')].map((r) => ({ i: Number(r.dataset.index), top: r.getBoundingClientRect().top - t.top, bottom: r.getBoundingClientRect().bottom - t.top, busy: r.hasAttribute("aria-busy") }))
    .filter((r) => r.bottom > 0 && r.top < t.height);
});
const fromEnd = (page: Page) => page.evaluate(() => {
  const t = document.querySelector('[data-testid="transcript"]')!;
  return t.scrollHeight - t.clientHeight - t.scrollTop;
});

let app: ElectronApplication | undefined;
try {
  execFileSync(daemon, ["seed", "--data", data, "--sessions", "20", "--events", "50000"], { stdio: ["ignore", "ignore", "inherit"] });

  let page: Page;
  ({ app, page } = await launch());
  check("the list has 20 sessions", (await page.locator('[data-testid^="session-"]').count()) === 20);
  await page.click('[data-testid="session-s1"]');
  await sleep(500);
  const total = await page.evaluate(async () => {
    const { url, token } = await window.ade.connection();
    const body = await (await fetch(`${url}/sessions/s1/rows?limit=1`, { headers: { Authorization: `Bearer ${token}` } })).json();
    return body.rows[0].index + 1;
  });
  const first = await inView(page);
  check("a long session opens at the end", first.at(-1)?.i === total - 1 && (await fromEnd(page)) < 2, { total, last: first.at(-1)?.i });
  await shot(page, "1-session");

  // Jumps
  for (const target of [0, 10_000, 5_432, total - 3, 17, total - 1]) {
    await page.evaluate((i) => window.__adeBench.scrollToIndex(i), target);
    await sleep(350);
    const rows = await inView(page);
    const row = rows.find((r) => r.i === target);
    const placed = row && (Math.abs(row.top) < 30 || (await fromEnd(page)) < 2);
    check(`jump to ${target}`, !!placed && rows.every((r) => !r.busy), { top: row && Math.round(row.top) });
  }

  // Scrolling up with the wheel, frame by frame: rows may only move by what was scrolled.
  await page.evaluate(() => window.__adeBench.scrollToIndex(12_000));
  await sleep(400);
  const box = (await page.locator('[data-testid="transcript"]').boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.evaluate(() => {
    const t = document.querySelector('[data-testid="transcript"]')!;
    const s = (window.seen = { on: true, up: 0, wrong: 0, worst: 0, blank: 0, frames: 0 });
    let last = new Map<string, number>();
    const look = () => {
      if (!s.on) return;
      // After this frame's layout and corrections.
      setTimeout(() => {
        const view = t.getBoundingClientRect();
        const now = new Map<string, number>();
        let covered = view.top;
        for (const r of t.querySelectorAll<HTMLElement>('[data-testid="row"]')) {
          const b = r.getBoundingClientRect();
          if (b.bottom <= view.top || b.top >= view.bottom) continue;
          now.set(r.dataset.index!, b.bottom);
          covered = Math.max(covered, b.bottom);
        }
        const moves = [...now].filter(([i]) => last.has(i)).map(([i, y]) => y - last.get(i)!);
        if (moves.length) {
          s.frames++;
          const spread = Math.max(...moves) - Math.min(...moves);
          // Content going up while the wheel goes the other way is a jump.
          const against = Math.max(0, -Math.min(...moves));
          s.worst = Math.max(s.worst, against);
          if (against > 1) s.wrong++;
          if (spread > 1) s.up++;
        }
        if (covered < view.bottom - 30) s.blank++;
        last = now;
      });
      requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  });
  for (let i = 0; i < 150; i++) {
    await page.mouse.wheel(0, -120);
    await sleep(8);
  }
  await sleep(300);
  const up = await page.evaluate(() => { window.seen.on = false; return window.seen; });
  check("scrolling up never jumps", up.frames > 50 && up.wrong === 0, up);
  check("no blank area while scrolling up", up.blank === 0, up.blank);
  check("rows in the page stay under 150", (await stats(page)).maxRowsInDom <= 150, (await stats(page)).maxRowsInDom);

  // Streaming, read in the middle, then at the end
  await page.click('[data-testid="session-s2"]');
  await sleep(300);
  await page.click('[data-testid="session-s1"]');
  await page.evaluate(() => window.__adeBench.scrollToIndex(9_000));
  await sleep(400);
  await page.evaluate(() => window.__adeBench.resetStats());
  await post(page, "/bench/load", { sessions: ["s1", "s2"], updatesPerSecond: 200 });
  const still = (await inView(page))[0]!;
  await sleep(1_500);
  const same = (await inView(page))[0]!;
  check("new text does not move a reader", still.i === same.i && Math.abs(still.top - same.top) < 1, { still, same });
  await page.evaluate(() => {
    const t = document.querySelector('[data-testid="transcript"]')!;
    t.scrollTop = t.scrollHeight;
  });
  await sleep(400);
  // An outside witness for "only the growing row is drawn again".
  await page.evaluate(() => {
    const s = (window.seen = { max: 0, changes: 0, observer: undefined as any });
    s.observer = new MutationObserver((list) => {
      const rows = new Set(list.filter((m) => !(m.target as Element).classList?.contains("rows"))
        .map((m) => (m.target instanceof Element ? m.target : m.target.parentElement)?.closest('[data-testid="row"]')).filter(Boolean));
      s.max = Math.max(s.max, rows.size);
      s.changes += rows.size;
    });
    s.observer.observe(document.querySelector('[data-testid="transcript"]')!, { subtree: true, childList: true, characterData: true });
  });
  let apart = 0;
  // At least 20 looks, and until enough has changed. A busy computer draws fewer frames in the same time.
  for (let i = 0; i < 20 || (i < 200 && await page.evaluate(() => window.seen.changes) <= 20); i++) {
    await sleep(100);
    apart = Math.max(apart, await fromEnd(page));
  }
  check("the end follows new text", apart < 2, apart);
  const live = await stats(page);
  check("one commit per frame at most", live.maxCommitsPerFrame === 1, live.maxCommitsPerFrame);
  check("text redraws only its own row", live.otherRowRenders === 0, live.otherRowRenders);
  const seen = await page.evaluate(() => { window.seen.observer.disconnect(); return { max: window.seen.max, changes: window.seen.changes }; });
  // A frame can hold the end of one row and the start of the next.
  check("the page agrees: few rows change per frame", seen.changes > 20 && seen.max <= 2, seen);

  // Typing with accents and an input method, during the load
  await page.click('[data-testid="composer"]');
  await page.evaluate(() => window.__adeBench.resetStats());
  await page.keyboard.type("Olá, ação ");
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.imeSetComposition", { text: "にほ", selectionStart: 2, selectionEnd: 2 });
  await sleep(200);
  await cdp.send("Input.insertText", { text: "日本" });
  check("accents and input methods work", (await page.inputValue('[data-testid="composer"]')) === "Olá, ação 日本", await page.inputValue('[data-testid="composer"]'));
  await page.keyboard.press("Enter");
  await page.locator(".row.user", { hasText: "Olá, ação 日本" }).first().waitFor({ timeout: 10_000 }).catch(() => {});
  check("sending empties the composer and adds a row", (await page.inputValue('[data-testid="composer"]')) === "" && (await page.locator(".row.user", { hasText: "Olá, ação 日本" }).count()) >= 1);
  await shot(page, "2-streaming");

  // Scrolling away from the end stops following
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, -300);
  await sleep(300);
  const left = (await inView(page))[0]!;
  await sleep(700);
  const later = (await inView(page))[0]!;
  check("scrolling up stops following", left.i === later.i && Math.abs(left.top - later.top) < 1, { left, later });

  // A hidden window. Electron does not always tell the page that it is hidden, so this takes away
  // visibility and animation frames in the page itself.
  const hidden = await page.evaluate(async () => {
    const rows = document.querySelector(".rows")!;
    let drawn = 0;
    const real = window.requestAnimationFrame;
    Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
    window.requestAnimationFrame = () => 0;
    await new Promise((r) => setTimeout(r, 200));
    const observer = new MutationObserver(() => drawn++);
    observer.observe(rows, { subtree: true, childList: true, characterData: true });
    const from = window.__adeBench.stats().lastSeq.s1!;
    await new Promise((r) => setTimeout(r, 3_000));
    const to = window.__adeBench.stats().lastSeq.s1!;
    const whileHidden = drawn;
    delete (document as any).visibilityState;
    window.requestAnimationFrame = real;
    document.dispatchEvent(new Event("visibilitychange"));
    await new Promise((r) => setTimeout(r, 300));
    observer.disconnect();
    return { events: to - from, drawn: whileHidden };
  });
  check("a hidden window keeps up without drawing", hidden.events > 100 && hidden.drawn === 0, hidden);

  // Drops
  await page.evaluate(() => window.__adeBench.resetStats());
  for (let i = 0; i < 30; i++) {
    const { reconnects } = await stats(page);
    await post(page, "/bench/drop");
    await page.waitForFunction((n) => window.__adeBench.stats().connected && window.__adeBench.stats().reconnects > n, reconnects, { timeout: 10_000 });
    await sleep((i * 37) % 200);
  }
  const { lastSeq } = await post(page, "/bench/stop");
  await page.waitForFunction((want) => ["s1", "s2"].every((id) => window.__adeBench.stats().lastSeq[id] === want[id]), lastSeq, { timeout: 10_000 }).catch(() => {});
  const after = await stats(page);
  check("a drop makes no extra updates", after.maxCommitsPerFrame === 1, after.maxCommitsPerFrame);
  check("30 drops lose and repeat nothing", after.gaps === 0 && after.duplicates === 0 && after.lastSeq.s1 === lastSeq.s1 && after.lastSeq.s2 === lastSeq.s2, { ...after, want: lastSeq });

  // Every row at the end shows what the server has
  await page.evaluate(() => window.__adeBench.scrollToIndex(1e9));
  const wrongRows = () => page.evaluate(async () => {
    const { url, token } = await window.ade.connection();
    const { rows } = await (await fetch(`${url}/sessions/s1/rows?limit=200`, { headers: { Authorization: `Bearer ${token}` } })).json();
    // Fences and list numbers are Markdown, not text on screen.
    const plain = (s: string) => s.replace(/^\s*```.*$/gm, "").replace(/^\s*\d+\. /gm, "").replace(/[^\p{L}\p{N}]/gu, "");
    return rows.filter((r: any) => {
      const el = document.querySelector(`[data-testid="row"][data-index="${r.index}"]`);
      return el && r.type !== "tool" && plain(el.textContent!) !== plain(r.text);
    }).map((r: any) => ({ index: r.index, text: r.text.slice(0, 200) }));
  });
  // The last of the text can take a moment to be drawn on a busy computer.
  let wrong = await wrongRows();
  for (let i = 0; i < 100 && wrong.length > 0; i++) {
    await sleep(100);
    wrong = await wrongRows();
  }
  check("text on screen is the server's text", wrong.length === 0, wrong);

  // Diff
  const diffMs: number[] = [];
  for (let i = 0; i < 5; i++) {
    diffMs.push(Math.round(await page.evaluate(() => new Promise<number>((done) => {
      const from = performance.now();
      const o = new PerformanceObserver((list) => { for (const m of list.getEntriesByName("ade:diff-painted")) { o.disconnect(); done(m.startTime - from); } });
      o.observe({ type: "mark" });
      document.querySelector<HTMLElement>('[data-testid="open-diff"]')!.click();
    }))));
    if (i === 4) break;
    await page.click('[data-testid="open-diff"]');
    await sleep(200);
  }
  const parts = await page.evaluate(() => performance.getEntriesByType("resource").filter((r) => r.name.endsWith("/diff/bench")).map((r) => Math.round(r.duration)));
  const lines = await page.locator(".line").count();
  check("the diff opens with few lines in the page", lines > 20 && lines < 200, { ms: diffMs, request: parts, lines });

  // Terminals
  await page.click('[data-testid="open-terminal"]');
  await sleep(700);
  await page.keyboard.type("printf 'x%sy' 42 > /dev/null; echo ready\n");
  await sleep(500);
  check("one tool at a time", (await page.locator('[data-testid="diff"]').count()) === 0);
  for (let i = 0; i < 2; i++) await page.click('[data-testid="new-terminal"]');
  await page.click('[data-testid="open-flood"]');
  await sleep(300);
  const terminals = page.locator('[data-testid^="terminal-"]');
  check("four terminals at most, and one on screen", (await terminals.count()) === 4 && (await page.locator('[data-testid="new-terminal"]').isDisabled()) && (await terminals.evaluateAll((all) => all.filter((e) => (e as HTMLElement).offsetWidth > 0).length)) === 1);
  await sleep(1_500);
  // Looks at pixels, because nothing else proves that a terminal shows its output.
  const screen = page.locator(".pty:not([hidden]) .pty-screen");
  const before = await screen.screenshot();
  await sleep(300);
  check("a terminal shows what it prints", !before.equals(await screen.screenshot()));
  await page.locator('[data-testid="shell-tab"]').first().click();
  await sleep(300);
  const quiet = await screen.screenshot();
  await page.keyboard.type("seq 1 40\n");
  await sleep(500);
  check("a tab shows its own terminal, and the keys go there", !quiet.equals(await screen.screenshot()));
  await page.keyboard.press("Alt+KeyD");
  check("Option keys belong to the terminal", (await page.locator('[data-testid="diff"]').count()) === 0);
  await page.click('[data-testid="session-s2"]');
  // The change waits for the next frame.
  await page.locator(".side").waitFor({ state: "hidden" });
  check("another session hides them, and they stay", (await terminals.count()) === 4);
  await page.keyboard.press("Alt+KeyD");
  await page.locator('[data-testid="diff"]').waitFor();
  await page.keyboard.press("Alt+KeyD");
  await page.click('[data-testid="session-s1"]');
  await screen.waitFor();
  check("the session still has its tool", true);
  await page.locator('[data-testid="shell-tab"]').last().click();
  // Frames while a terminal prints without end
  const frames = await page.evaluate(() => new Promise<{ fps: number; worst: number }>((done) => {
    const times: number[] = [];
    const f = (t: number) => { times.push(t); if (times.length < 240) requestAnimationFrame(f); else {
      const gaps = times.slice(1).map((t, i) => t - times[i]!);
      done({ fps: Math.round(1000 / (gaps.reduce((a, b) => a + b, 0) / gaps.length)), worst: Math.round(Math.max(...gaps)) });
    } };
    requestAnimationFrame(f);
  }));
  check("frames continue while a terminal prints", frames.fps > 50, frames);
  await shot(page, "3-terminals");

  // Safety
  const safe = await page.evaluate(async () => {
    const before = location.href;
    const popup = window.open("https://example.com");
    location.href = "https://example.com";
    await new Promise((r) => setTimeout(r, 300));
    const remote = await fetch("https://example.com").then(() => "allowed", () => "blocked");
    return { stayed: location.href === before, popup: popup === null, remote, node: typeof (window as any).require, keys: Object.keys(window.ade) };
  });
  check("no navigation, windows, remote requests or Node", safe.stayed && safe.popup && safe.remote === "blocked" && safe.node === "undefined", safe);
  check("the page gets exactly these from the shell", safe.keys.sort().join() === "bench,connection,folderOf,getVersion,installed,leaveServer,lookNow,notify,onInstalled,onOpenSession,onPageEscape,onPageLeaves,openLink,openPage,openTailscale,pagePart,pickFolder,quit,server,setAutostart,setLooking,setRole,setStep,setTextSize,setup,version", safe.keys);

  // Start again from the cache
  await sleep(2_200);
  await app.close();
  ({ app, page } = await launch());
  await page.waitForFunction(() => performance.getEntriesByName("ade:rows-painted").length > 0).catch(() => {});
  const again = await marks(page);
  check("the second start shows cached rows", again.find((m) => m.name === "ade:rows-painted")?.source === "cache", again);
  const switched: string[] = [];
  for (const id of ["s2", "s1", "s2"]) {
    switched.push(await page.evaluate((id) => new Promise<string>((done) => {
      const from = performance.now();
      const o = new PerformanceObserver((list) => { for (const m of list.getEntriesByName("ade:rows-painted") as PerformanceMark[]) if (m.detail.sessionId === id) { o.disconnect(); done(`${Math.round(m.startTime - from)} ms ${m.detail.source}`); } });
      o.observe({ type: "mark" });
      document.querySelector<HTMLElement>(`[data-testid="session-${id}"]`)!.click();
    }), id));
  }
  check("switching uses the cache", switched.every((s) => s.endsWith("cache")), switched);
} catch (error) {
  check("the run finished", false, String(error));
} finally {
  await app?.close().catch(() => {});
  rmSync(folder, { recursive: true, force: true });
}
console.log(failures === 0 ? "All checks passed" : `${failures} checks failed`);
process.exit(failures === 0 ? 0 : 1);
