// Checks the chat of the desktop app with a pretend server: images, folded turns, plans and messages that wait.
// Usage: node test/chat.ts [--app <folder with a built app>] [--shots <folder>]
import { rmSync } from "node:fs";
import type { ElectronApplication, Page } from "playwright-core";
import { FakeServer } from "../../../packages/client/test/fake-server.ts";
import { addTurn, MINUTE, pictures, story } from "./chat-story.ts";
import { check, finish, folder, launch, shot, sleep, until } from "./harness.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const composer = id("composer");

const fromEnd = (page: Page) => page.evaluate(() => { const t = document.querySelector('[data-testid="transcript"]')!; return t.scrollHeight - t.clientHeight - t.scrollTop; });
const open = async (page: Page, session: string) => {
  await page.click(id(`session-${session}`));
  await until(`${session} is open`, async () => (await page.locator(composer).getAttribute("data-session")) === session && (await page.locator(`${id("row")}:not([aria-busy])`).count()) > 0);
  await sleep(300);
};
/** Clicks a line, and looks at each frame until the chat stands still: how far did the line move? */
const toggle = (page: Page, line: number) => page.evaluate(async (line) => {
  const find = () => document.querySelectorAll<HTMLElement>('[data-testid="fold"]')[line]!;
  const before = find().getBoundingClientRect().top;
  // Each turn took another time, so its words say which line it is.
  const words = find().textContent;
  let worst = 0;
  find().click();
  for (let i = 0; i < 30; i++) {
    await new Promise(requestAnimationFrame);
    await new Promise((done) => setTimeout(done));
    const now = [...document.querySelectorAll<HTMLElement>('[data-testid="fold"]')].find((e) => e.textContent === words);
    worst = Math.max(worst, now ? Math.abs(now.getBoundingClientRect().top - before) : Number.POSITIVE_INFINITY);
  }
  return worst;
}, line);

const server = await new FakeServer().start();
server.agents = [{ id: "claude", name: "Claude" }];
story(server);
for (const session of ["pay", "limits", "invoices"]) server.add(session, { kind: "notice", rowId: "n0", level: "info", text: "Started" });
let app: ElectronApplication | undefined;
try {
  let page: Page;
  ({ app, page } = await launch({ ADE_URL: server.url, ADE_TOKEN: server.token }));
  // Counts the addresses of images that were made and not given back.
  await page.addInitScript(() => {
    const w = window as any;
    w.urls = new Set();
    const [make, drop] = [URL.createObjectURL, URL.revokeObjectURL];
    URL.createObjectURL = (b: Blob) => { const url = make.call(URL, b); w.urls.add(url); return url; };
    URL.revokeObjectURL = (url: string) => { w.urls.delete(url); drop.call(URL, url); };
  });
  const images = await pictures(page, server, {
    before: { name: "checkout-before.png", width: 750, height: 1334, draw: "before" },
    after: { name: "checkout-after.png", width: 750, height: 1334, draw: "after" },
    orders: { name: "orders.png", width: 1600, height: 1000, draw: "wide" },
  });

  // A long session: 45 turns, and only what is not folded is asked for and drawn
  for (let i = 0; i < 45; i++) addTurn(server, "invoices", `t${i}`, { ask: `Invoice step ${i}`, work: 60, minutes: 5 + i, answer: `Step ${i} is done. All tests pass.` });
  await sleep(200);
  server.requests.length = 0;
  await page.reload();
  await open(page, "invoices");
  const lines = page.locator(id("fold"));
  await until("old turns are folded", async () => (await lines.count()) > 5);
  check("the line says how long and how much", (await lines.last().textContent()) === "Worked for 49 min53 steps", await lines.last().textContent());
  check("a folded chat is at its end", (await fromEnd(page)) < 2, await fromEnd(page));
  const drawn = await page.evaluate(() => [...document.querySelectorAll(".rows > .row")].map((e) => e.className));
  check("folded rows are not in the page", drawn.every((name) => !name.includes("tool")) && drawn.length < 120, drawn.length);
  await page.evaluate(() => window.__adeBench.scrollToIndex(0));
  await sleep(700);
  const start = { missing: await page.locator(`${id("row")}[aria-busy]`).count(), top: await page.evaluate(() => document.querySelector(".transcript")!.scrollTop), asked: server.requests.filter((r) => r.includes("/rows")).length };
  check("the start of a folded chat is there without the rest", start.missing === 0 && start.top < 20, start);

  const moved = await toggle(page, 2);
  check("opening keeps the line in its place", moved < 1, moved);
  await until("the rows of an open turn are loaded", async () => (await page.locator(".row.tool").count()) > 5 && (await page.locator(`${id("row")}[aria-busy]`).count()) === 0);
  const back = await toggle(page, 2);
  check("closing keeps the line in its place", back < 1 && (await page.locator(".row.tool").count()) === 0, back);

  // At the end: the chat becomes too short for the place of the line, so there is empty space below
  await page.evaluate(() => window.__adeBench.scrollToIndex(1e9));
  await sleep(300);
  const last = (await lines.count()) - 1;
  check("opening the last turn keeps its line in place", (await toggle(page, last)) < 1);
  const box = (await page.locator(id("transcript")).boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, 500);
  await sleep(300);
  const at = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>('[data-testid="fold"]')].findLastIndex((e) => e.getAttribute("aria-expanded") === "true"));
  check("closing it keeps the line in place too", (await toggle(page, at)) < 1);
  check("an open turn is remembered", (await lines.last().getAttribute("aria-expanded")) === "false");

  // Scrolling through folded turns, and never more than 150 rows
  await page.evaluate(() => window.__adeBench.resetStats());
  for (let i = 0; i < 60; i++) { await page.mouse.wheel(0, -200); await sleep(8); }
  await sleep(300);
  const stats = await page.evaluate(() => window.__adeBench.stats());
  check("few rows are in the page, and nothing is lost", stats.maxRowsInDom <= 150 && stats.gaps === 0 && stats.duplicates === 0, stats);

  // A turn that the user watches
  await page.evaluate(() => window.__adeBench.scrollToIndex(1e9));
  await sleep(300);
  const first = server.rows("invoices").length;
  const count = await lines.count();
  server.turn("invoices", { start: first, end: null, startedAt: Date.now() - MINUTE, endedAt: null, steps: 0, images: 0, keep: [] });
  const watched = addTurn(server, "invoices", "watched", { ask: "One more thing", work: 30, answer: "That is done too.", tell: false });
  await until("the chat follows a turn", async () => (await fromEnd(page)) < 2 && (await page.locator(".row.text", { hasText: "That is done too." }).count()) === 1);
  const rows = await page.evaluate(() => document.querySelector(".sizer")!.clientHeight);
  server.turn("invoices", { ...watched, changed: true });
  await sleep(200);
  check("a turn that the user watched stays open", (await page.locator(".row.tool").count()) > 5 && (await lines.count()) <= count);
  check("its changes are in a card", (await page.locator(id("result")).textContent())?.startsWith("9 files changed+204 −88") === true, await page.locator(id("result")).textContent());
  check("the chat still follows its end", (await fromEnd(page)) < 2 && (await page.evaluate(() => document.querySelector(".sizer")!.clientHeight)) > rows);
  await page.fill(composer, "Thank you");
  await page.press(composer, "Enter");
  await until("the next message folds it", async () => (await page.locator(".row.tool").count()) === 0 && (await fromEnd(page)) < 2);
  check("the card is gone with the next message or stays with its turn", (await page.locator(id("result")).count()) <= 1);

  // A finished run with images
  addTurn(server, "pay", "pay", {
    ask: "Fix storefront #94. Show me how checkout looks on a small phone when you're done.", work: 71, question: true, changed: true, images: [[images.before, images.after], [images.orders]],
    answer: "The Pay button is visible again on all six phone sizes that I tried. The banner had a fixed height of 280 px. It is now 120 px, with both buttons side by side.",
  });
  server.turns.set("pay", server.turns.get("pay")!.map((turn) => ({ ...turn, images: 8 })));
  await open(page, "pay");
  const tiles = page.locator(id("image"));
  await until("the images are shown", async () => (await page.locator(`${id("image")} img`).count()) === 2);
  check("images come from blob: addresses", await page.locator(`${id("image")} img`).evaluateAll((all) => all.every((e) => (e as HTMLImageElement).src.startsWith("blob:"))));
  const sizes = await tiles.evaluateAll((all) => all.map((e) => [Math.round((e as HTMLElement).offsetWidth), Math.round((e as HTMLElement).offsetHeight)].join("x")));
  check("two images are as large as in the design", sizes.join() === "332x208,332x208", sizes);
  check("they are called before and after", (await page.locator(".tile-label").allTextContents()).join() === "Before,After");
  await shot(page, "1-finished-run");

  // The viewer
  await tiles.last().click();
  const viewer = page.locator(id("viewer"));
  await viewer.waitFor();
  await until("it shows all images of the session", async () => ((await viewer.locator("header p").textContent()) ?? "").startsWith("3 of 3 in this session"));
  await until("the image is there", async () => await viewer.locator(".viewer-stage img").isVisible());
  await sleep(300);
  await shot(page, "2-viewer");
  const place = () => viewer.locator(".viewer-stage img").evaluate((e) => (e as HTMLElement).style.transform);
  await page.keyboard.press("1");
  check("1 shows one pixel for one pixel", (await page.locator(id("viewer-percent")).textContent()) === "100%");
  const same = await place();
  await page.keyboard.press("ArrowLeft");
  await until("the image before it is shown", async () => (await viewer.locator("h2").textContent()) === "checkout-before.png" && (await viewer.locator(".viewer-stage").getAttribute("data-busy")) === null);
  check("an image of the same size keeps the place", (await place()) === same, [same, await place()]);
  await page.keyboard.press("ArrowLeft");
  await until("another size fits again", async () => (await page.locator(id("viewer-fit")).getAttribute("aria-pressed")) === "true" && (await viewer.locator("h2").textContent()) === "orders.png" && (await viewer.locator(".viewer-stage").getAttribute("data-busy")) === null);
  await page.keyboard.press("+");
  await page.mouse.move(600, 400);
  await page.keyboard.down("Meta");
  await page.mouse.wheel(0, -200);
  await page.keyboard.up("Meta");
  await sleep(100);
  check("Cmd and the wheel zoom", Number.parseInt((await page.locator(id("viewer-percent")).textContent())!, 10) > 100, await page.locator(id("viewer-percent")).textContent());
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await until("the last image is back", async () => (await viewer.locator("h2").textContent()) === "checkout-after.png");
  await sleep(200);
  // A stand-in, because the test must not replace what the user has on the clipboard.
  await page.evaluate(() => {
    navigator.clipboard.write = async ([item]) => { (window as any).copied = { types: item!.types, size: (await item!.getType("image/png")).size }; };
  });
  await page.click(id("viewer-copy"));
  await until("copying works", async () => (await viewer.locator("header p").textContent()) === "Copied");
  check("the copy is a PNG", await page.evaluate(() => (window as any).copied.types.join() === "image/png" && (window as any).copied.size > 1000));
  const saved = app.evaluate(({ session }) => new Promise<string>((done) => session.defaultSession.once("will-download", (event, item) => { event.preventDefault(); done(item.getFilename()); })));
  await page.click(id("viewer-save"));
  check("saving gives the file its name", (await saved) === "checkout-after.png", await saved);
  await page.keyboard.press("Escape");
  await until("Escape closes the viewer", async () => (await viewer.count()) === 0);
  await until("the focus is on the image again", async () => await tiles.last().evaluate((e) => document.activeElement === e), 1_000);
  check("whole images are let go", (await page.evaluate(() => [...(window as any).urls].length)) <= 2 + 3, await page.evaluate(() => (window as any).urls.size));

  await page.click(id("see-changes"));
  await page.locator(id("diff")).waitFor();
  await page.click(id("see-changes"));
  check("See changes opens the changes, and never closes them", (await page.locator(id("diff")).count()) === 1);
  check("with a panel, the tiles are smaller", (await tiles.first().evaluate((e) => (e as HTMLElement).offsetWidth)) < 332);
  await page.click(id("open-diff"));

  // Attaching
  server.tell("pay", { seesImages: false });
  const paste = (type: string, name: string, size = 0) => page.evaluate(async ([type, name, size]) => {
    const canvas = document.createElement("canvas");
    canvas.width = 300; canvas.height = 200;
    canvas.getContext("2d")!.fillRect(0, 0, 200, 90);
    const file = type === "image/png" && !size ? await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!))) : new Blob([new Uint8Array((size as number) || 10)]);
    const data = new DataTransfer();
    data.items.add(new File([file], name as string, { type: type as string }));
    document.querySelector('[data-testid="composer"]')!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, [type, name, size] as const);
  const attached = page.locator(".attached li");
  await paste("image/png", "screen.png");
  await until("a pasted image is uploaded", async () => (await attached.getAttribute("data-state")) === "ready");
  check("the app says that the agent can't see it", (await page.locator(id("blind")).textContent()) === "Claude can't see images. It gets the path of the file.");
  await paste("text/plain", "notes.txt");
  await paste("image/png", "huge.png", 11 * 1024 * 1024);
  await until("a wrong file is refused", async () => ((await page.locator(".attached [role=alert]").textContent()) ?? "").includes("larger than 10 MB"));
  check("only the good one is there", (await attached.count()) === 1);
  await page.press(composer, "Enter");
  await until("an image alone can be sent", async () => server.received.some((m) => m.type === "prompt" && m.text === "" && m.images?.length === 1) && (await attached.count()) === 0);
  await until("it is in the chat", async () => (await page.locator(".row.user .tile.small img").count()) === 1);
  await paste("image/png", "screen.png");
  await attached.locator(".remove").click();
  await until("an image can be taken away", async () => (await attached.count()) === 0);

  // Messages that wait, and the plan
  server.busy.add("limits");
  server.add("limits", { kind: "user", rowId: "l-u", text: "Each API key should get at most 100 requests a minute." });
  server.add("limits", { kind: "text_start", rowId: "l-t" }, { kind: "text_delta", rowId: "l-t", text: "I count the requests of each key in Redis, and answer with 429 when there are too many." }, { kind: "text_end", rowId: "l-t" });
  const entries = ["Read how keys are checked", "Count requests for each key", "Write the migration", "Test the limits", "Describe them in the docs"];
  const plan = (done: number) => entries.map((text, i) => ({ text, status: i < done ? "completed" as const : i === done ? "in_progress" as const : "pending" as const }));
  server.add("limits", { kind: "plan", rowId: "l-p", index: 3, entries: plan(1) });
  server.add("limits", { kind: "tool_start", rowId: "l-1", verb: "Edit", target: "src/limits.ts" }, { kind: "tool_end", rowId: "l-1", ok: true, result: "+36 −4", preview: "", outputBytes: 0 }, { kind: "tool_start", rowId: "l-2", verb: "Run", target: "pnpm test limits" });
  server.plans.set("limits", plan(1));
  await open(page, "limits");
  server.add("limits", { kind: "plan", rowId: "l-p", index: 3, entries: plan(2) });
  await until("the plan says where the agent is", async () => (await page.locator(id("plan")).textContent()) === "Step 3 of 5: Write the migration");
  await page.click(id("plan"));
  check("a click shows all of it", (await page.locator(".plan-now li").count()) === 5);
  await page.click(id("plan"));
  check("the chat has one plan", (await page.locator(".row.plan").count()) === 1 && (await page.locator('.row.plan [data-status="completed"]').count()) === 2);
  check("only Stop is here without text", (await page.locator(id("stop")).count()) === 1 && (await page.locator(id("send")).count()) === 0);

  const waiting = page.locator(id("waiting"));
  await page.fill(composer, "Use 200 a minute for paid keys");
  check("the button says when the agent reads it", (await page.locator(id("send")).textContent()) === "Send at next step");
  await page.press(composer, "Enter");
  await until("a message waits", async () => (await waiting.count()) === 1 && (await page.inputValue(composer)) === "");
  check("it is not in the chat", (await page.locator(".row.user").count()) === 1);
  await page.fill(composer, "Then add a page to the docs");
  await page.press(composer, "ControlOrMeta+Enter");
  await until("Cmd+Enter waits for the end of the turn", async () => (await waiting.count()) === 2 && ((await waiting.last().textContent()) ?? "").includes("Reads this when the turn ends"));
  check("the first one is read at the next step", ((await waiting.first().textContent()) ?? "").includes("Reads this at the next step"));
  await shot(page, "3-waiting-and-plan");
  await page.fill(composer, "half a thought");
  await waiting.last().locator(id("waiting-edit")).click();
  await until("editing keeps what was typed", async () => (await page.inputValue(composer)) === "Then add a page to the docs\n\nhalf a thought");
  await until("the message no longer waits", async () => (await waiting.count()) === 1);
  for (const text of ["Two", "Three", "Four"]) server.wait("limits", [...server.waiting("limits").messages, { id: text, text, images: [], when: "after_turn" }]);
  await until("more than two are counted", async () => (await waiting.count()) === 2 && (await page.locator(".waiting-more").textContent()) === "2 more");
  await waiting.last().locator(id("waiting-now")).click();
  await until("one can go now", async () => (await page.locator(".row.user", { hasText: "Two" }).count()) === 1);
  server.wait("limits", server.waiting("limits").messages, true);
  await until("a pause is explained", async () => ((await waiting.first().textContent()) ?? "").includes("Paused because you stopped"));
  await waiting.first().locator(id("waiting-remove")).click();
  await until("one can be removed", async () => server.waiting("limits").messages.length === 2);
  await waiting.first().locator(id("waiting-now")).click();
  await until("Send goes on after a pause", async () => server.received.some((m) => m.type === "waiting_resume"));

  server.tell("limits", { steers: false });
  await until("an agent that can't steer reads it later", async () => (await page.locator(id("send")).textContent()) === "Send after this turn");
  const sentNow = () => server.received.filter((m) => m.type === "waiting_now").length;
  const before = sentNow();
  await page.press(composer, "ControlOrMeta+Enter");
  await until("Cmd+Enter stops the agent and sends", async () => sentNow() === before + 1);

  // Typing and new text
  const busy = await page.evaluate(() => window.__adeBench.stats());
  check("nothing was lost or repeated", busy.gaps === 0 && busy.duplicates === 0, busy);
  // Without the page: whoever comes back to a session finds its last turn folded.
  const fold = addTurn(server, "invoices", "away", { ask: "Another one", work: 20, answer: "Done as well." });
  await open(page, "invoices");
  await until("a turn that ended while the user was away is folded", async () => (await page.locator(".row.tool").count()) === 0 && (await lines.last().count()) === 1 && fold.end !== null);
} catch (error) {
  check("the run finished", false, String(error));
} finally {
  await app?.close().catch(() => {});
  await server.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
