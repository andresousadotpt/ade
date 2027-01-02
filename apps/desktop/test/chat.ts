// Checks the chat of the desktop app with a pretend server: images, folded turns, plans and messages that wait.
// Usage: node test/chat.ts [--app <folder with a built app>] [--shots <folder>]
import { rmSync } from "node:fs";
import type { ElectronApplication, Page } from "playwright-core";
import type { Check } from "../../../packages/client/src/protocol.ts";
import { FakeServer } from "../../../packages/client/test/fake-server.ts";
import { addTurn, compact, MINUTE, pictures, story, SUMMARY, think, THOUGHT } from "./chat-story.ts";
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
const logo = (color: string) => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" rx="4" fill="${color}"/><path d="M5 4h6v8H5z" fill="none" stroke="#111"/></svg>`)}`;
server.agents = [{ id: "claude", name: "Claude" }, { id: "opencode", name: "OpenCode", icon: logo("#eee") }, { id: "codex", name: "Codex", icon: logo("#9cf") }];
story(server);
for (const session of ["pay", "limits", "invoices"]) server.add(session, { kind: "notice", rowId: "n0", level: "info", text: "Started" });
server.files = ["src/reports/orders.ts", "test/reports/orders.test.ts", "src/middleware/auth.ts", "db/migrations/0042_session_index.sql", "src/db/client.ts", "README.md", "docs/my notes.md", "docs/rate-limits.md"];
const models = (names: string[]) => names.map((name) => ({ value: name.toLowerCase().replaceAll(" ", "-"), name }));
const codex = { id: "codex", name: "Codex", models: models(["GPT-6"]) };
server.names = {
  agents: [{ id: "opencode", name: "OpenCode", models: models(["DeepSeek V4.1 Flash", "DeepSeek V4.1 Flash Fast", "DeepSeek V4 Pro"]) }, codex],
  servers: [{ machine: "a1", name: "", agents: false }, { machine: "b2", name: "mac-mini", agents: true }, { machine: "c3", name: "homelab", agents: true }],
};
server.there.set("b2", [codex]);
server.commands = [
  { name: "review", description: "Look for bugs before a pull request", hint: "what to look at" }, { name: "init", description: "Write a file with rules for agents", hint: null },
  { name: "compact", description: "Shorten the conversation so far", hint: null }, { name: "pr-comments", description: "Read the comments of a pull request", hint: null },
];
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
  const work = server.rows("pay").filter((row) => row.type === "tool").map(({ index }) => index);
  const commands = [
    { row: work[3]!, kinds: ["tests"], command: "pnpm test checkout", state: "passed", exitCode: 0, changedSince: false }, { row: work[4]!, kinds: ["lint"], command: "pnpm lint", state: "passed", exitCode: 0, changedSince: true },
    { row: work[5]!, kinds: ["build"], command: "pnpm build | tail -5", state: "unknown", exitCode: 0, changedSince: false }, { row: work[6]!, kinds: ["types"], command: "pnpm typecheck", state: "failed", exitCode: 2, changedSince: false },
  ] satisfies Check[];
  server.turn("pay", { ...server.turns.get("pay")!.at(-1)!, images: 8, checks: commands });
  await open(page, "pay");
  const tiles = page.locator(id("image"));
  await until("the images are shown", async () => (await page.locator(`${id("image")} img`).count()) === 2);
  check("images come from blob: addresses", await page.locator(`${id("image")} img`).evaluateAll((all) => all.every((e) => (e as HTMLImageElement).src.startsWith("blob:"))));
  const sizes = await tiles.evaluateAll((all) => all.map((e) => [Math.round((e as HTMLElement).offsetWidth), Math.round((e as HTMLElement).offsetHeight)].join("x")));
  check("two images are as large as in the design", sizes.join() === "332x208,332x208", sizes);
  check("they are called before and after", (await page.locator(".tile-label").allTextContents()).join() === "Before,After");
  await shot(page, "1-finished-run");

  // The checks of the turn
  const checks = page.locator(id("check"));
  const said = await checks.evaluateAll((all) => all.map((e) => [".check-title", "code", ".since"].map((part) => e.querySelector(part)!.textContent).join("|")));
  check("the checks say what their exit codes say, and what failed comes first", said.join("\n") === [
    "Type check failed|pnpm typecheck|exit 2", "Build: result unknown|pnpm build | tail -5|", "Tests passed|pnpm test checkout|after the last edit", "Lint passed|pnpm lint|files changed since",
  ].join("\n"), said);
  await checks.first().click();
  await until("a click goes to the command", () => page.evaluate((row) => document.activeElement?.closest<HTMLElement>(".row")?.dataset.index === String(row), work[6]!));
  check("it is on screen", await page.evaluate(() => { const { top, bottom } = document.activeElement!.getBoundingClientRect(); const chat = document.querySelector(".transcript")!.getBoundingClientRect(); return top >= chat.top && bottom <= chat.bottom; }));
  await lines.last().click();
  await page.evaluate(() => window.__adeBench.scrollToIndex(1e9));
  await until("the turn is folded again", async () => (await tiles.count()) === 2);

  // The viewer
  const addresses = () => page.evaluate(() => (window as any).urls.size as number);
  const beforeViewer = await addresses();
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
  // Only the small ones of its strip can stay.
  check("whole images are let go", (await addresses()) <= beforeViewer + 3, [beforeViewer, await addresses()]);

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

  {
    // Comments on an image
    const stage = viewer.locator(".viewer-stage");
    const isShown = (name: string) => until(`${name} is shown`, async () => (await viewer.locator("h2").textContent()) === name && (await stage.getAttribute("data-busy")) === null && (await stage.locator("img").count()) === 1);
    const at = async (x: number, y: number) => { const box = (await stage.locator("img").first().boundingBox())!; return { x: box.x + box.width * x, y: box.y + box.height * y }; };
    const drag = async (from: { x: number; y: number }, to: { x: number; y: number }) => { await page.mouse.move(from.x, from.y); await page.mouse.down(); await page.mouse.move((from.x + to.x) / 2, (from.y + to.y) / 2); await page.mouse.move(to.x, to.y); await page.mouse.up(); };
    /** Where the marks are on the image, in thousandths. */
    const marks = async () => {
      const image = (await stage.locator("img").first().boundingBox())!;
      const boxes = await stage.locator(".mark").evaluateAll((all) => all.map((e) => { const { x, y, width, height } = e.getBoundingClientRect(); return { x, y, width, height }; }));
      return boxes.map(({ x, y, width, height }) => [(x - image.x) / image.width, (y - image.y) / image.height, width / image.width, height / image.height].map((part) => Math.round(part * 1000)));
    };
    const field = page.locator(id("comment-field"));
    const pins = page.locator(id("pin"));
    const near = (a: number[], b: number[]) => a.length === b.length && a.every((n, i) => Math.abs(n - b[i]!) <= 3);
    await tiles.nth(1).click();
    await isShown("checkout-after.png");
    await page.keyboard.press("c");
    await page.locator(id("comments")).waitFor();
    await until("the image has made room for the comments", () => stage.evaluate((e) => {
      const middle = ({ left, right }: DOMRect) => (left + right) / 2;
      return e.clientWidth < 1200 && Math.abs(middle(e.getBoundingClientRect()) - middle(e.querySelector("img")!.getBoundingClientRect())) < 1;
    }));
    await drag(await at(0.9, 0.97), await at(0.1, 0.8));
    await field.waitFor();
    check("dragging chooses an area in any direction", near((await marks())[0]!, [100, 800, 800, 170]), await marks());
    await page.keyboard.type("Make both buttons look the same. Nobody should feel pushed to accept.");
    await shot(page, "2a-comment");
    await page.keyboard.press("Enter");
    await until("Enter saves the comment", async () => (await pins.count()) === 1 && (await field.count()) === 0);
    await page.keyboard.press("1");
    await until("the image is large", async () => (await page.locator(id("viewer-percent")).textContent()) === "100%");
    check("the area stays on its part of the image", near((await marks())[0]!, [100, 800, 800, 170]), await marks());
    const box = (await stage.boundingBox())!;
    const spot = { x: box.x + 200, y: box.y + 150 };
    const image = (await stage.locator("img").boundingBox())!;
    const wanted = [((spot.x - image.x) / image.width) * 1000, ((spot.y - image.y) / image.height) * 1000, 0, 0];
    await page.mouse.click(spot.x, spot.y);
    await field.waitFor();
    await page.keyboard.type("Too small");
    await page.keyboard.press("Enter");
    await until("a click makes a point", async () => (await pins.count()) === 2);
    check("a point is where the click was, also in a large image", near((await marks())[1]!, wanted), [await marks(), wanted]);
    await page.keyboard.press("+");
    await page.keyboard.press("0");
    check("and when all of it fits again", near((await marks())[1]!, wanted), await marks());
    for (const key of ["ArrowDown", "ArrowDown", "ArrowLeft", "Shift+ArrowRight", "Shift+ArrowRight", "Shift+ArrowDown", "Enter"]) await page.keyboard.press(key);
    await field.waitFor();
    check("the keyboard makes an area, too", near((await marks()).at(-1)!, [490, 510, 20, 10]), await marks());
    await page.keyboard.type("Wrong place");
    await page.keyboard.press("Enter");
    await until("three comments are in the list", async () => (await page.locator(`${id("comments")} li`).count()) === 3);
    await pins.nth(2).click();
    await page.click(id("comment-remove"));
    await until("a comment can be removed", async () => (await pins.count()) === 2);
    await pins.nth(1).click();
    check("a number opens its comment", (await field.inputValue()) === "Too small");
    await field.fill("Say that the total includes tax.");
    await page.keyboard.press("Enter");
    await until("a comment can be changed", async () => (await page.locator(`${id("comments")} li`).nth(1).textContent()) === "2Say that the total includes tax.");
    await shot(page, "2b-comments");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    await until("Escape leaves the comments, and then the viewer", async () => (await viewer.count()) === 0);
    await tiles.nth(1).click();
    await isShown("checkout-after.png");
    check("comments wait in the viewer", (await pins.count()) === 2);
    await page.click(id("comments-add"));
    await until("the comments are in the composer", async () => (await page.locator(id("commented")).textContent()) === "checkout-after.png2 comments" && (await viewer.count()) === 0);
    await until("the focus is in the composer", () => page.evaluate(() => document.activeElement?.getAttribute("data-testid") === "composer"));
    await page.locator(`${id("commented")} button`).first().click();
    await isShown("checkout-after.png");
    check("the chip opens the image with its comments", (await pins.count()) === 2 && (await page.locator(id("comments-add")).count()) === 0);
    await page.keyboard.press("Escape");
    await until("the viewer is closed", async () => (await viewer.count()) === 0);
    await page.fill(composer, "Please change these two things");
    await shot(page, "2c-comments-in-composer");
    await page.press(composer, "Enter");
    await until("the message has the comments", async () => (await page.locator(id("said-comments")).count()) === 1 && (await page.locator(id("commented")).count()) === 0);
    const sent = server.received.findLast((m) => m.type === "prompt")!;
    check("the server gets the image, the places and the words", sent.type === "prompt" && sent.images?.join() === images.after.id && sent.comments?.length === 2 && sent.comments.every((one) => one.image === images.after.id)
      && near([sent.comments[0]!.x, sent.comments[0]!.y, sent.comments[0]!.width, sent.comments[0]!.height], [100, 800, 800, 170]) && sent.comments[1]!.text === "Say that the total includes tax.", sent);
    await shot(page, "2d-comments-sent");

    // Comparing two images
    await tiles.nth(1).click();
    await isShown("checkout-after.png");
    const transforms = () => stage.locator("img").evaluateAll((all) => all.map((e) => (e as HTMLElement).style.transform));
    const two = () => until("two images are shown", async () => (await stage.locator("img").count()) === 2 && (await stage.getAttribute("data-busy")) === null);
    await page.keyboard.press("d");
    await two();
    check("the two of a pair are beside each other, the older one first", (await stage.getAttribute("data-way")) === "side" && (await stage.locator(".tile-label").allTextContents()).join() === "Before,After" && (await stage.locator("img").first().getAttribute("alt")) === "checkout-before.png");
    await shot(page, "2e-side-by-side");
    await page.keyboard.press("1");
    await page.mouse.move(box.x + 1000, box.y + 300);
    await page.mouse.wheel(0, 120);
    await until("both are large", async () => (await page.locator(id("viewer-percent")).textContent()) === "100%");
    check("both images move together", new Set(await transforms()).size === 1, await transforms());
    await page.click(id("compare-slider"));
    const slider = page.locator(id("slider"));
    await slider.waitFor();
    await page.keyboard.press("0");
    check("the slider has the focus", await slider.evaluate((e) => document.activeElement === e));
    const line = () => slider.evaluate((e) => Number(e.getAttribute("aria-valuenow")));
    await page.keyboard.press("ArrowRight");
    check("the arrows move the line", (await line()) === 52, await line());
    const wide = (await stage.boundingBox())!;
    await drag({ x: wide.x + wide.width * 0.52, y: wide.y + 200 }, { x: wide.x + wide.width * 0.47, y: wide.y + 300 });
    check("the mouse moves it, and not the images", Math.abs((await line()) - 47) <= 1 && (await page.locator(id("viewer-fit")).getAttribute("aria-pressed")) === "true", await line());
    await shot(page, "2f-slider");
    await viewer.locator(".strip button").nth(0).click();
    await until("another image can be chosen", async () => ((await viewer.locator("header p").textContent()) ?? "").startsWith("Sizes differ: 1600 × 1000 and 750 × 1334"));
    await page.keyboard.press("Escape");
    await until("Escape shows one image again", async () => (await stage.locator("img").count()) === 1);
    await page.keyboard.press("Escape");
    await until("and then closes the viewer", async () => (await viewer.count()) === 0);
  }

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

  // Small steps are one line, and the newest step is not one of them
  const from = server.rows("limits").length;
  for (let i = 0; i < 5; i++) server.add("limits", { kind: "tool_start", rowId: `l-s${i}`, verb: i % 2 ? "Search" : "Read", target: `src/keys/part-${i}.ts` }, { kind: "tool_end", rowId: `l-s${i}`, ok: true, result: "40 lines", ms: 900, preview: "", outputBytes: 0 });
  const running = { start: 0, end: null, startedAt: Date.now() - MINUTE, endedAt: null, steps: 0, images: 0, keep: [], changed: false };
  server.turn("limits", { ...running, small: [{ start: from, end: from + 3, ms: 14_200 }] });
  const small = page.locator(id("small-steps"));
  await until("small steps are one line", async () => (await small.textContent()) === "4 tool calls14 s");
  check("the newest one is still there", (await page.locator('.tool-line:has-text("src/keys/")').count()) === 1 && (await page.locator('.tool-line:has-text("part-4.ts")').count()) === 1);
  await small.click();
  await until("a click shows them", async () => (await page.locator('.tool-line:has-text("src/keys/")').count()) === 5);
  check("with what they did", ((await page.locator('.tool-line:has-text("part-1.ts")').textContent()) ?? "").startsWith("Searched"));
  await small.click();
  const atEnd = () => page.evaluate(() => { const box = document.querySelector(".transcript")!; return box.scrollHeight - box.scrollTop - box.clientHeight < 2; });
  await until("and another one hides them", async () => (await page.locator('.tool-line:has-text("src/keys/")').count()) === 1);

  // A command that waits for a yes, and how long it took
  const options = [{ id: "yes", name: "Allow once", kind: "allow_once" as const }, { id: "no", name: "Refuse", kind: "reject_once" as const }];
  const run = page.locator('.tool-line:has-text("pnpm test limits")');
  check("a command says that it runs", (await run.textContent())?.includes("Running") === true);
  server.add("limits", { kind: "ask", rowId: "l-a", title: "Run a command", detail: "pnpm test limits", detailBytes: 16, options, tool: "l-2" });
  await until("the chat follows its end again", atEnd);
  await until("or that it waits for you", async () => (await run.textContent())?.includes("Waiting for you") === true);
  check("the question names the server", ((await page.locator('.card[data-state="open"] .ask-title').textContent()) ?? "").startsWith("Run this command on "), (await page.locator('.card[data-state="open"] .ask-title').textContent()) ?? "");
  await shot(page, "12b-small-steps");
  server.add("limits", { kind: "ask_end", rowId: "l-a", answer: "yes" }, { kind: "tool_end", rowId: "l-2", ok: true, result: "exit 0", exitCode: 0, ms: 4_120, preview: "", outputBytes: 0 });
  await until("the end has the code and the time", async () => (await run.textContent())?.endsWith("exit 0, 4.1 s") === true);
  check("and the past tense", (await run.textContent())?.startsWith("Ran") === true && (await page.locator('.tool-line:has-text("src/limits.ts")').textContent())?.startsWith("Edited") === true);

  const waiting = page.locator(id("waiting"));
  await page.fill(composer, "Use 200 a minute for paid keys");
  check("the button says when the agent reads it", (await page.locator(id("send")).getAttribute("aria-label")) === "Send at next step");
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
  await until("an agent that can't steer reads it later", async () => (await page.locator(id("send")).getAttribute("aria-label")) === "Send after this turn");
  const sentNow = () => server.received.filter((m) => m.type === "waiting_now").length;
  const before = sentNow();
  await page.press(composer, "ControlOrMeta+Enter");
  await until("Cmd+Enter stops the agent and sends", async () => sentNow() === before + 1);

  // The lists for files and commands
  const list = page.locator(id("suggestion"));
  const names = () => list.locator("span").allTextContents();
  const marked = () => page.locator(`${id("suggestion")}[aria-selected="true"]`).textContent();
  /** Without the space that gives each icon some room. */
  const field = async () => (await page.inputValue(composer)).replaceAll("\u00a0", "");
  const chips = async () => (await page.locator(".chips mark").allTextContents()).map((text) => text.replace("\u00a0", ""));
  await page.fill(composer, "");
  await page.click(composer);
  await page.keyboard.type("Make the report faster, see @");
  await until("@ alone lists files", async () => (await list.count()) === server.files.length);
  check("a name comes before its folder", (await marked()) === "orders.tssrc/reports", await marked());
  const area = await page.evaluate(() => ({ list: document.querySelector('[data-testid="suggestions"]')!.getBoundingClientRect(), composer: document.querySelector(".composer")!.getBoundingClientRect(), row: document.querySelector('[data-testid="suggestion"]')!.clientHeight }));
  check("six rows are in view, right above the composer", Math.abs(area.list.height - 6 * area.row) <= 8 && Math.abs(area.list.bottom - area.composer.top) <= 1.5, area);
  await shot(page, "4-files");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  check("the arrows move, and the cursor stays in the text", (await marked()) === "auth.tssrc/middleware" && (await page.evaluate(() => document.activeElement!.getAttribute("aria-activedescendant") === document.querySelector('[aria-selected="true"]')!.id)));
  await page.keyboard.type("ord");
  await until("typing makes the list shorter", async () => (await names()).join() === "orders.ts,orders.test.ts");
  await page.keyboard.press("Enter");
  check("Enter takes the file, and sends nothing", (await field()) === "Make the report faster, see @orders.ts " && (await list.count()) === 0, await field());
  await page.keyboard.type("and @notes");
  await until("a name with a space is found", async () => (await names()).join() === "my notes.md");
  await page.keyboard.press("Tab");
  await page.keyboard.type("too");
  check("both are chips", (await chips()).join()  === "@orders.ts,@my notes.md" && (await page.locator(".chip-at .i").count()) === 2, await chips());
  const places = await page.evaluate(() => {
    const field = document.querySelector<HTMLTextAreaElement>('[data-testid="composer"]')!;
    const layer = document.querySelector<HTMLElement>(".chips")!;
    const [a, b] = [field, layer].map((e) => { const s = getComputedStyle(e); return [s.font, s.lineHeight, s.letterSpacing, s.whiteSpace, s.overflowWrap, s.wordBreak, e.clientWidth, e.scrollHeight].join(); });
    return [a, b];
  });
  check("the chips have the same lines as the text", places[0] === places[1], places);
  await shot(page, "5-chips");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  check("behind a chip, no list opens", (await list.count()) === 0 && (await chips()).length === 2);
  await page.keyboard.press("Backspace");
  await until("one Backspace takes a whole chip", async () => (await field()) === "Make the report faster, see @orders.ts and ");
  await page.keyboard.press("ControlOrMeta+z");
  await until("undo brings it back", async () => (await field()).startsWith("Make the report faster, see @orders.ts and @my notes.md") && (await chips()).length === 2);
  await page.keyboard.press("End");
  await page.keyboard.type(" @auth");
  await until("another file is found", async () => (await names()).join() === "auth.ts");
  await page.keyboard.press("Escape");
  check("Escape closes the list and keeps the text", (await list.count()) === 0 && (await field()).endsWith("@auth"));
  await page.keyboard.type(".ts");
  await sleep(200);
  check("it stays closed for this word", (await list.count()) === 0);
  await page.click(id("session-pay"));
  await until("the field of another session is empty", async () => (await field()) === "");
  await open(page, "limits");
  check("a draft keeps its chips", (await chips()).length === 2 && (await list.count()) === 0);
  server.busy.delete("limits");
  await page.press(composer, "Enter");
  await until("the field is empty", async () => (await field()) === "" && (await chips()).length === 0);
  const sent = server.received.findLast((m) => m.type === "prompt");
  check("the server gets the files that were chosen", sent?.type === "prompt" && sent.files?.join() === "src/reports/orders.ts,docs/my notes.md" && sent.text === 'Make the report faster, see @src/reports/orders.ts and @"docs/my notes.md" @auth.ts', sent);
  const bubble = page.locator(".row.user").last();
  await until("they are chips in the chat", async () => (await bubble.locator(id("chip")).allTextContents()).join() === "orders.ts,my notes.md");
  await shot(page, "6-chips-in-the-chat");

  // Models, agents and servers are in the same list
  const offers = () => list.evaluateAll((all) => all.map((one) => `${one.querySelector("span:not(.agent)")!.textContent}, ${one.querySelector("small")!.textContent}`).join("; "));
  await page.fill(composer, "");
  await page.click(composer);
  await page.keyboard.type("Make the monthly orders report faster. Ask @re");
  await until("files come with two letters", async () => (await list.count()) > 0);
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await page.keyboard.type("dee");
  await until("a name finds models of every agent", async () => (await offers()) === ["Flash", "Flash Fast"].map((end) => `DeepSeek V4.1 ${end}, OpenCode on This computer`).concat("DeepSeek V4 Pro, OpenCode on This computer").join("; "));
  await shot(page, "8-models");
  await page.keyboard.press("Enter");
  await page.keyboard.type("to write a benchmark on @mac");
  await until("a name finds servers", async () => (await offers()) === "mac-mini, Server");
  await page.keyboard.press("Enter");
  await page.keyboard.type("and have @cod");
  await until("the same agent is on two servers", async () => (await offers()) === "Codex, Agent on This computer; Codex, Agent on mac-mini");
  await shot(page, "9-agents");
  await page.keyboard.press("Enter");
  await page.keyboard.type("review @ord");
  await until("files are there, too", async () => (await list.count()) === 2);
  await page.keyboard.press("Enter");
  check("they stand in the text with their names", (await field()) === "Make the monthly orders report faster. Ask @DeepSeek V4.1 Flash to write a benchmark on @mac-mini and have @Codex review @orders.ts ", await field());
  const logos = await page.evaluate(() => [...document.querySelectorAll(".chip-at")].map((at) => ({ on: at.getBoundingClientRect().width, icon: at.querySelector("i > *")!.getBoundingClientRect().width, kind: at.querySelector("i > *")!.tagName })));
  check("each has its logo, in the place of the @", logos.length === 4 && logos.every(({ on, icon }) => icon >= 12 && icon <= on + 2) && logos[0]!.kind === "IMG" && logos[2]!.kind === "IMG", logos);
  await shot(page, "10-chosen");
  await page.press(composer, "Enter");
  await until("it is sent", async () => (await field()) === "");
  const told = server.received.findLast((m) => m.type === "prompt");
  check("the server hears who was chosen", told?.type === "prompt" && JSON.stringify(told.named) === JSON.stringify([{ text: "DeepSeek V4.1 Flash", agent: "opencode", model: "deepseek-v4.1-flash" }, { text: "mac-mini", server: "b2" }, { text: "Codex", agent: "codex" }]) && told.text.endsWith("have @Codex review @src/reports/orders.ts"), told);
  await until("and the chat shows them", async () => (await bubble.locator(id("chip")).allTextContents()).join() === "DeepSeek V4.1 Flash,mac-mini,Codex,orders.ts" && (await bubble.locator("img.agent").count()) === 2);
  await shot(page, "11-chosen-in-the-chat");
  await page.keyboard.type("@homelab");
  await until("a server without an answer is there, but pale", async () => (await offers()) === "homelab, Server, no answer" && (await list.first().getAttribute("data-away")) === "true");
  await page.fill(composer, "");

  await page.keyboard.type("/");
  await until("/ lists the commands", async () => (await names()).join() === "/review,/init,/compact,/pr-comments");
  await shot(page, "7-commands");
  await page.keyboard.type("co");
  check("names that start with the word are first", (await names()).join() === "/compact,/pr-comments");
  await list.last().click();
  check("a click takes a command, and the cursor stays", (await field()) === "/pr-comments " && (await page.evaluate(() => document.activeElement?.matches('[data-testid="composer"]'))) === true, await field());
  await page.fill(composer, "");
  await page.keyboard.type("/compact");
  await until("the whole name is in the list", async () => (await names()).join() === "/compact");
  await page.keyboard.press("Enter");
  await until("Enter sends a command that is there already", async () => (await bubble.textContent()) === "/compact");
  const asked = server.requests.filter((r) => r.includes("/find")).length;
  await page.keyboard.type("@zzz");
  await until("nothing fits", async () => server.requests.filter((r) => r.includes("/find")).length > asked && (await list.count()) === 0);
  await page.keyboard.press("Enter");
  await until("Enter sends when nothing fits", async () => (await bubble.textContent()) === "@zzz");
  check("text that nobody chose is not a file", server.received.findLast((m) => m.type === "prompt")?.type === "prompt" && !("files" in server.received.findLast((m) => m.type === "prompt")!));

  // The agent makes its context smaller. From the mockup 44
  const says = (rowId: string, text: string) => server.add("pay", { kind: "text_start", rowId }, { kind: "text_delta", rowId, text }, { kind: "text_end", rowId });
  await open(page, "pay");
  says("c-t0", "The loop is fixed and the tests pass. Session lookups are slow without an index, so I added a migration for it.");
  const compacting = page.locator(id("compacting"));
  const compaction = page.locator(id("compaction"));
  let ends = compact(server, "pay", "c-1");
  await until("the chat says that the context gets smaller", async () => /^Compacting context\d+ s$/.test((await compacting.textContent()) ?? ""), 5_000);
  const moves = () => compacting.locator(".words").evaluate((e) => getComputedStyle(e).animationName);
  check("its words shimmer", (await moves()) === "shimmer");
  await page.emulateMedia({ reducedMotion: "reduce" });
  check("but not with less motion", (await moves()) === "none");
  await page.emulateMedia({ reducedMotion: null });
  await shot(page, "30-compacting");
  ends({ summary: SUMMARY });
  await until("and then that it is done", async () => (await compaction.textContent()) === "Context compactedShow summary" && (await compacting.count()) === 0);
  // The size comes later, with the next answer.
  ends({ after: 19_900, summary: SUMMARY });
  await until("with both sizes", async () => (await compaction.textContent()) === "Context compacted367K → 19.9K tokensShow summary");
  check("the summary is closed", (await page.locator(id("summary")).count()) === 0);
  await page.click(id("summary-toggle"));
  await until("a click shows it", async () => ((await page.locator(id("summary")).textContent()) ?? "").endsWith("in db/migrations."));
  check("as text with its marks", (await page.locator(`${id("summary")} code`).count()) === 2 && (await page.locator(`${id("summary")} p`).count()) === 3);
  says("c-t1", "I'll add the migration now.");
  await until("the next answer is below it", async () => (await page.locator(".row.text").last().textContent()) === "I'll add the migration now.");
  await shot(page, "31-compacted");
  compact(server, "pay", "c-2")();
  compact(server, "pay", "c-3")({ fails: "Request too large (413)" });
  compact(server, "pay", "c-4")({ stopped: true });
  await until("each end has its words", async () => (await compaction.allTextContents()).slice(1).join("|") === "Context compacted|Context could not be compacted|Compacting was stopped");
  check("with the reason of the agent", (await page.locator(".compaction-why").allTextContents()).join() === "Request too large (413)");
  await shot(page, "32-compaction-ends");
  await page.click(id("summary-toggle"));
  await until("another click hides the summary", async () => (await page.locator(id("summary")).count()) === 0);

  // What the agent thinks: one quiet line, and the text only with a click
  const thought = page.locator(id("thought"));
  const thoughtText = page.locator(id("thought-text"));
  const loads = () => server.requests.filter((path) => path.endsWith("/h-1/output")).length;
  const thinks = think(server, "pay", "h-1");
  await until("the chat says that the agent thinks", async () => (await thought.textContent()) === "Thinking");
  thinks.says("The user wants");
  check("nobody asks for a text that nobody sees", loads() === 0 && (await thoughtText.count()) === 0);
  await thought.click();
  await until("a click shows it while it goes on", async () => (await thoughtText.textContent()) === "The user wants");
  thinks.says(THOUGHT);
  await until("and more of it comes", async () => ((await thoughtText.textContent()) ?? "").endsWith("while the shop is open."));
  await shot(page, "33-thinking");
  thinks.ends();
  await until("then it says how long it took", async () => (await thought.textContent()) === "Thought for 12 s");
  check("and stays open, as text with its marks", (await thoughtText.locator("li").count()) === 2 && (await thoughtText.locator("code").count()) === 1);
  says("h-t1", "An index on the token is enough.");
  await shot(page, "34-thought");
  await thought.click();
  await until("another click hides it", async () => (await thoughtText.count()) === 0);
  await page.evaluate(() => localStorage.setItem("ade:thoughts", "open"));
  const second = think(server, "pay", "h-2");
  second.says("Now the migration.");
  await until("with the setting, a new one begins open", async () => (await thoughtText.allTextContents()).at(-1) === "Now the migration.");
  second.ends(40);
  await until("a short one has no time", async () => (await thought.last().textContent()) === "Thought");
  await thought.last().click();
  await until("and it can be closed", async () => !(await thoughtText.allTextContents()).includes("Now the migration."));
  think(server, "pay", "h-3").ends(3_000);
  await until("one without a text is no button", async () => (await thought.last().evaluate((e) => e.tagName)) === "DIV");
  await page.evaluate(() => localStorage.removeItem("ade:thoughts"));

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
