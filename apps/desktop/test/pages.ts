// Pages of agents in the chat, and pages that try to get out of their frame. docs/pages.md is the contract.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/pages.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { rmSync } from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { CHART } from "./chat-story.ts";
import { built, check, finish, folder, launch, shot, sleep, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
type Session = { id: string; status: string };

/** Nothing may ever connect to it. */
const calls: string[] = [];
const trap = createServer((socket) => {
  calls.push("a connection");
  socket.on("data", (data) => calls.push(String(data).split("\r")[0]!));
  socket.on("error", () => {});
  socket.end("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
});
await new Promise<void>((done) => trap.listen(0, "127.0.0.1", done));
const out = `http://127.0.0.1:${(trap.address() as { port: number }).port}`;

let app: ElectronApplication | undefined;
try {
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent One") }));
  const acme = project("work/acme-api");
  const count = (name: string) => page.locator(id(name)).count();
  const tell = async (text: string) => {
    await page.fill(id("composer"), text);
    await page.press(id("composer"), "Enter");
  };
  const show = (one: { title: string; html: string; height?: number }) => `tool show_page ${JSON.stringify(one)}`;
  const { session } = await home<{ session: Session }>(page, "POST", "/sessions", { agent: "pretend", folder: acme, text: "hello", worktree: false });
  const isDone = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions.find((one) => one.id === session.id)?.status === "done";
  await until("the first turn ends", isDone);
  await page.click(id(`session-${session.id}`));
  await page.locator(id("transcript")).waitFor();

  // A chart
  await tell(show(CHART));
  const inside = page.frameLocator(id("agent-page-frame")).last();
  await until("the page is in the chat", async () => (await count("agent-page-frame")) === 1 && (await inside.locator("h2").count()) === 1);
  check("its title is above", (await page.locator(id("agent-page")).getAttribute("data-value")) === CHART.title);
  check("it is as high as the agent said", (await page.locator(id("agent-page-frame")).evaluate((e) => e.getBoundingClientRect().height)) === CHART.height);
  check("nothing of it has to scroll", await inside.locator("html").evaluate((e) => e.scrollHeight <= innerHeight && e.scrollWidth <= innerWidth), await inside.locator("html").evaluate((e) => [e.scrollHeight, innerHeight]));
  check("it has the colours of the app", (await inside.locator("html").evaluate((e) => getComputedStyle(e).backgroundColor)) === (await page.locator("html").evaluate((e) => getComputedStyle(e).backgroundColor)) && (await inside.locator("rect").first().evaluate((e) => getComputedStyle(e).fill)) === "rgb(231, 102, 36)");
  check("the chat shows no approval and no other line for it", (await count("ask")) === 0 && (await page.locator(".row.tool").count()) === 0);
  await until("the turn ends", isDone);
  await shot(page, "page");

  // Its own process, and no right
  const frames = () => app!.evaluate(({ BrowserWindow }) => {
    const { mainFrame } = BrowserWindow.getAllWindows()[0]!.webContents;
    return mainFrame.framesInSubtree.map((frame) => ({ main: frame === mainFrame, origin: frame.origin, process: frame.osProcessId }));
  });
  const all = await frames();
  const own = all.find((frame) => frame.main)!;
  check("it runs in another process than ADE, with no origin", all.length === 2 && all.every((frame) => frame.main || (frame.process !== own.process && frame.origin === "null")), all);

  // Larger
  await page.click(id("agent-page-larger"));
  await until("it is in the whole window", async () => (await page.locator(`${id("agent-page-viewer")} ${id("agent-page-frame")}`).count()) === 1 && (await page.frameLocator(`${id("agent-page-viewer")} ${id("agent-page-frame")}`).locator("h2").count()) === 1);
  await shot(page, "larger");
  await page.keyboard.press("Escape");
  await until("Esc closes it", async () => (await count("agent-page-viewer")) === 0);

  // The keys
  await inside.locator("h2").click();
  await until("a click in it gives it the keys", () => page.evaluate(() => document.activeElement?.tagName === "IFRAME"));
  await page.locator(id("composer")).hover();
  await until("they come back when the pointer leaves it", () => page.evaluate(() => document.activeElement?.tagName !== "IFRAME"));

  // What the server lets through, because the policy stops it
  const styles = `<style>@import "${out}/import"; @font-face { font-family: x; src: url(${out}/font) } p { font-family: x; background: url(${out}/background) } @keyframes k { to { opacity: 0 } } p { animation: k 1s infinite }</style>`;
  const loads = `<p id="seen">Words</p><img src="${out}/img" srcset="${out}/set 2x"><svg><image href="${out}/svg"/><use href="${out}/use#a"/><filter><feImage href="${out}/filter"/></filter></svg><input type="image" src="${out}/input"><table background="${out}/table"><tr><td>1</table>`;
  await tell(show({ title: "Evil\u202E <b>page</b>", html: styles + loads, height: 9_000 }));
  await until("the page that wants to load is in the chat", async () => (await count("agent-page-frame")) === 2 && (await inside.locator("#seen").count()) === 1);
  check("its title is plain text with hidden characters visible", (await page.locator(`${id("agent-page")} h3`).last().textContent()) === "Evil<U+202E> <b>page</b>");
  check("no page is higher than 800 pixels", (await page.locator(id("agent-page-frame")).last().evaluate((e) => e.getBoundingClientRect().height)) === 800);
  check("nothing in it moves by itself", (await inside.locator("#seen").evaluate((e) => getComputedStyle(e).animationName)) === "none");
  await until("the turn of it ends", isDone);

  // What a sketch of a screen has, and what goes
  const sketch = `<!doctype html><html><head><title>Sign in</title><style>
    :root { --gap: 12px } body { padding: 20px } .card { background: var(--surface); border: 1px solid var(--border); border-radius: 10px; padding: var(--gap); box-shadow: 0 2px 8px rgb(0 0 0 / 40%); transform: translate(4px, 2px); position: sticky }
    .card { & h3 { color: var(--info) } &:hover { opacity: .9 } } @media (width > 100px) { .card > p { font-weight: 700; animation: k 1s } } .tab { display: none } #second:checked ~ .tab { display: block } p::after { content: "</b>\\2022" }
    </style></head><body class="sheet"><div class="card" id="card" onclick="1"><h3>Sign in\u200B</h3><p id="bold">One&nbsp;line</p><input id="field" value="name@example.com"><button>Go on</button></div>
    <input type="radio" name="tab" checked><label for="second">Second</label><input type="radio" name="tab" id="second"><p class="tab" id="tab">Second tab</p><x-note>A word</x-note><p id="last">end</p></body></html>`;
  await tell(show({ title: "Sketch", html: sketch, height: 400 }));
  await until("the sketch is in the chat", async () => (await page.locator(`${id("agent-page")}[data-value="Sketch"] iframe`).count()) === 1 && (await inside.locator("#last").count()) === 1);
  const looks = await inside.locator("body").evaluate((body) => {
    const of = (what: string, pseudo?: string) => getComputedStyle(body.querySelector(what)!, pseudo);
    const { backgroundColor, borderTopWidth, paddingTop, boxShadow, transform, position } = of("#card");
    return { body: [body.className, getComputedStyle(body).paddingTop], card: [backgroundColor !== "rgba(0, 0, 0, 0)", borderTopWidth, paddingTop, boxShadow !== "none", transform, position], bold: [of("#bold").fontWeight, of("#bold").animationName, of("#bold", "::after").content], title: body.querySelector("h3")!.textContent, nested: of("h3").color === of("#card").color, text: body.textContent!.includes("A word"), space: body.querySelector("#bold")!.textContent, clicks: body.querySelector("#card")!.hasAttribute("onclick"), field: (body.querySelector("#field") as HTMLInputElement).value };
  });
  check("its styles are as it wrote them, without what moves or sticks", JSON.stringify(looks) === JSON.stringify({ body: ["sheet", "20px"], card: [true, "1px", "12px", true, "matrix(1, 0, 0, 1, 4, 2)", "static"], bold: ["700", "none", `"</b>•"`], title: "Sign in<U+200B>", nested: false, text: true, space: "One\u00a0line", clicks: false, field: "name@example.com" }), looks);
  await inside.locator("label").click();
  check("a click on a label changes the tab", await inside.locator("#tab").isVisible());
  await shot(page, "sketch");
  await until("the turn of the sketch ends", isDone);

  // What the server refuses
  await tell(show({ title: "Script", html: `<script>fetch("${out}/script")</script>` }));
  await until("the agent hears why a page is refused", async () => (await page.locator(".row.text").allTextContents()).some((text) => text.includes("Leave out <script>")));
  check("it is not in the chat", (await page.locator(`${id("agent-page")}[data-value="Script"]`).count()) === 0);

  // The frame itself with its own policy, as if neither the server nor the app had looked
  const evil = `<link rel="preconnect" href="${out}"><link rel="dns-prefetch" href="${out}"><link rel="prefetch" href="${out}/prefetch"><link rel="preload" as="image" href="${out}/preload"><link rel="stylesheet" href="${out}/css">
    <meta http-equiv="refresh" content="0;url=${out}/refresh"><base href="${out}"><script>document.body.id = "ran"; fetch("${out}/script")</script><img src=x onerror="document.body.id = 'ran'"><iframe src="${out}/frame"></iframe><object data="${out}/object"></object><embed src="${out}/embed"><video src="${out}/video" poster="${out}/poster"></video>
    <a id="top" href="${out}/top" target="_top" ping="${out}/ping">top</a><a id="blank" href="${out}/blank" target="_blank">blank</a><a id="self" href="${out}/self">self</a><form action="${out}/form"><button id="send">Send</button></form><p id="end">end</p>`;
  await page.evaluate((html) => {
    const frame = document.querySelector<HTMLIFrameElement>('[data-testid="agent-page-frame"]')!.cloneNode() as HTMLIFrameElement;
    frame.id = "evil";
    frame.srcdoc = frame.srcdoc.replace(/<body>[^]*$/, () => `<body>${html}`);
    frame.style.cssText = "position: fixed; inset: 0; z-index: 9; width: 600px; height: 400px; background: white";
    document.body.append(frame);
  }, evil);
  const worst = page.frameLocator("#evil");
  await worst.locator("#end").waitFor();
  const address = page.url();
  for (const link of ["send", "top", "blank"]) await worst.locator(`#${link}`).click();
  // The time in which a request would come, or the page would leave.
  await sleep(1_500);
  check("no script ran in it", (await worst.locator("#ran").count()) === 0 && (await worst.locator("#end").count()) === 1);
  // The policy of the app stops this one, and the frame is empty then.
  await worst.locator("#self").click();
  await sleep(500);
  check("no link and no form went anywhere", page.url() === address && (await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length)) === 1);
  const last = (await frames()).filter((frame) => !frame.main);
  check("all of them share no process with ADE", last.every((frame) => frame.process !== own.process && frame.origin === "null"), last);
  check("nothing reached the network", calls.length === 0, calls);
  await page.evaluate(() => document.querySelector("#evil")!.remove());

  // After a restart of the page
  await page.reload();
  await page.locator(id(`session-${session.id}`)).click();
  await until("the last page is there again", async () => (await inside.locator("#last").count()) === 1);
  await until("and the first one, when it is near", async () => {
    await page.locator(id("transcript")).evaluate((e) => void (e.scrollTop -= 200));
    return page.frameLocator(id("agent-page-frame")).first().locator("h2").isVisible();
  });
} catch (error) {
  check("the whole test runs", false, error instanceof Error ? error.stack : String(error));
} finally {
  await app?.close().catch(() => {});
  trap.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
