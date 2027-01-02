// The message box: a quote of an answer, what is put aside, and earlier messages. docs/chat.md is the contract.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/message-box.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
type Session = { id: string; title: string; status: string };
const PICTURE = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
const box = id("composer");

let app: ElectronApplication | undefined;
try {
  const acme = project("work/acme-api");
  writeFileSync(join(acme, "orders.ts"), "export const orders = [];\n");
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const sessions = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions;
  const start = async (text: string) => {
    const { session } = await home<{ session: Session }>(page, "POST", "/sessions", { agent: "pretend", folder: acme, text });
    await until(`"${text}" ends`, async () => (await sessions()).find((one) => one.id === session.id)?.status === "done");
    return session.id;
  };
  const show = async (session: string, title: string) => {
    await page.click(id(`session-${session}`));
    await until(`${title} is open`, async () => (await page.locator(".chat .panel-header h1").textContent()) === title && (await page.locator(".session[aria-current] .status").textContent()) === "Done");
  };
  const value = () => page.inputValue(box);
  const has = (what: string, text: string) => until(what, async () => (await value()) === text);
  const press = (...keys: string[]) => keys.reduce((before, key) => before.then(() => page.keyboard.press(key)), Promise.resolve());
  const end = (message: string) => until(`"${message}" is answered`, async () => (await page.locator(".row.user .bubble").last().textContent()) === message && (await page.locator(".session[aria-current] .status").textContent()) === "Done");
  const say = async (text: string) => {
    await page.fill(box, text);
    await page.press(box, "Enter");
    await end(text.replace("@", ""));
  };
  const reply = page.locator(id("reply-to"));
  const gone = () => until("there is no button", async () => (await reply.count()) === 0);
  /** With the mouse, from the start of one text to the end of another. */
  const select = async (from: [selector: string, text: string], to: [selector: string, text: string]) => {
    const at = ([selector, text]: [string, string], isEnd: boolean) => page.locator(selector).last().evaluate((element, { text, isEnd }) => {
      const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
        const start = node.data.indexOf(text);
        if (start < 0) continue;
        const range = document.createRange();
        range.setStart(node, start);
        range.setEnd(node, start + text.length);
        const { left, right, top, height } = range.getBoundingClientRect();
        return { x: isEnd ? right - 1 : left + 1, y: top + height / 2 };
      }
      throw new Error(`no ${text}`);
    }, { text, isEnd });
    const [a, b] = [await at(from, false), await at(to, true)];
    await page.mouse.move(a.x, a.y);
    await page.mouse.down();
    await page.mouse.move((a.x + b.x) / 2, (a.y + b.y) / 2, { steps: 4 });
    await page.mouse.move(b.x, b.y, { steps: 4 });
  };

  const long = "Keep the invoices as they are\n\nThe lookup of the **orders** is slow, because `orders.ts` has no index.\n\nAdd one for the customer, and measure it again.";
  const first = await start("Make the orders report faster");
  const other = await start("Cut CI time in half");
  await show(first, "Make the orders report faster");
  await page.fill(box, `blocks ${long}`);
  await page.press(box, "Enter");
  const answer = ".transcript .row.text";
  await page.locator(`${answer} p:has-text("Add one for the customer")`).waitFor();
  await until("the turn is over", async () => (await page.locator(".session[aria-current] .status").textContent()) === "Done");

  // Reply to this
  await page.fill(box, "Two things.");
  await select([answer, "The lookup"], [answer, "customer"]);
  check("no button while the mouse selects", (await reply.count()) === 0);
  await page.mouse.up();
  await reply.waitFor();
  await shot(page, "1-select");
  await page.keyboard.press("Control+c");
  check("the selection stays, and can be copied", (await page.evaluate(() => getSelection()!.toString())).startsWith("The lookup of the orders"));
  await reply.click();
  const quote = "Two things.\n\n> The lookup of the orders is slow, because orders.ts has no index.\n>\n> Add one for the customer\n\n";
  check("the part is a quote below what was there", (await value()) === quote, await value());
  await gone();
  await page.keyboard.type("Which one?");
  check("the cursor is behind it", (await value()) === `${quote}Which one?`, await value());
  await shot(page, "2-quote");
  await page.press(box, "Enter");
  await end(`${quote}Which one?`);
  await until("the box is empty", async () => (await value()) === "");

  await page.locator(`${answer} p:has-text("Which one?")`).last().click({ clickCount: 3 });
  await reply.waitFor();
  check("three clicks select a whole paragraph", (await page.evaluate(() => getSelection()!.toString().trim())).endsWith("Which one?"));
  await page.locator(".transcript").hover();
  const before = (await reply.boundingBox())!;
  await page.mouse.wheel(0, -60);
  await until("the button goes along with the chat", async () => Math.abs(((await reply.boundingBox())?.y ?? 0) - before.y) > 20);
  await page.click(box);
  await gone();
  await select([".transcript .row.user .bubble", "Which one?"], [".transcript .row.user .bubble", "Which one?"]);
  await page.mouse.up();
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  check("an own message has no button", (await page.evaluate(() => getSelection()!.toString())) !== "" && (await reply.count()) === 0);
  await select([".transcript .row.user .bubble", "Two things"], [answer, "Which one?"]);
  await page.mouse.up();
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  check("neither has more than one answer", (await reply.count()) === 0);

  // In the side chat
  await page.click(box);
  await page.click(id("open-side"));
  await page.fill(id("side-text"), "Is an index large?");
  await page.press(id("side-text"), "Enter");
  const side = ".side-rows .row.text";
  await page.locator(`${side} p:has-text("Is an index large?")`).waitFor();
  await page.locator(id("side-works")).waitFor({ state: "detached" });
  await select([side, "index"], [side, "large?"]);
  await page.mouse.up();
  await reply.waitFor();
  await shot(page, "3-side-chat");
  await reply.click();
  check("a part of the side chat goes into its own field", (await page.inputValue(id("side-text"))) === "> index large?\n\n" && (await value()) === "", await page.inputValue(id("side-text")));
  await page.click(id("open-side"));
  await page.click(id("open-side"));
  await until("it stays there", async () => (await page.inputValue(id("side-text"))) === "> index large?\n\n");
  await page.click(id("open-side"));

  // Put aside
  const aside = page.locator(id("aside"));
  const images = () => page.locator(`.attached li`).count();
  await page.click(box);
  await press("Control+s");
  check("with nothing in the box and nothing aside, the key does nothing", (await aside.count()) === 0 && (await value()) === "");
  await page.keyboard.type("Look at @ord");
  await page.locator(id("suggestion")).first().waitFor();
  await press("Enter");
  await page.keyboard.type("and then the tests");
  const draft = await value();
  const chips = () => page.locator(".composer .chip-at").count();
  await page.setInputFiles('.composer input[type="file"]', { name: "slow.png", mimeType: "image/png", buffer: PICTURE });
  await page.locator('.attached li[data-state="ready"]').waitFor();
  await press("Control+s");
  await aside.waitFor();
  check("the box is empty, with its image", (await value()) === "" && (await images()) === 0);
  check("a line shows what is aside", /^Look at @orders\.ts.*and then the tests, 1 imagePut asideBring back$/.test((await aside.textContent())!), await aside.textContent());
  await shot(page, "4-aside");
  await say("Is it ready?");
  await press("Control+s");
  await has("the same key brings the text back", draft);
  await until("with its image, and the line is gone", async () => (await images()) === 1 && (await aside.count()) === 0);
  await until("and what was chosen", async () => (await chips()) === 1);

  await press("Control+s");
  await page.keyboard.type("A second one");
  await press("Control+s");
  await until("two are aside", async () => (await aside.textContent())!.includes("A second oneThe last of 2 put aside"));
  await show(other, "Cut CI time in half");
  check("another session has nothing aside", (await aside.count()) === 0);
  await show(first, "Make the orders report faster");
  await page.click(box);
  await page.keyboard.type("Something else");
  await page.click(id("aside-back"));
  await has("with a text in the box, it comes above that", "A second one\n\nSomething else");
  await page.click(id("aside-remove"));
  await until("the other one can be removed", async () => (await aside.count()) === 0);
  await page.fill(box, "");

  // Earlier messages
  await press("ArrowUp");
  await has("up brings the last message", "Is it ready?");
  await press("ArrowUp");
  await has("again goes further back", `${quote}Which one?`);
  await press("ArrowUp");
  await has("and further", `blocks ${long}`);
  await press("ArrowUp");
  await has("to the first one", "Make the orders report faster");
  await press("ArrowUp", "ArrowDown");
  await has("down comes forward", `blocks ${long}`);
  await press("ArrowDown", "ArrowDown");
  await has("to the last one", "Is it ready?");
  await shot(page, "5-earlier");
  await press("ArrowDown");
  await has("and then to the empty box", "");
  await press("ArrowDown");
  await press("ArrowUp");
  await has("from there, up begins again", "Is it ready?");
  await page.keyboard.type(" Really?");
  await press("ArrowUp");
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  check("a changed message stays", (await value()) === "Is it ready? Really?", await value());
  check("and the key moved the cursor", (await page.locator(box).evaluate((element: HTMLTextAreaElement) => element.selectionStart)) === 0);
  await page.fill(box, "");
  await page.keyboard.type("Read @ord");
  await page.locator(id("suggestion")).first().waitFor();
  await press("Enter", "Enter");
  await until("it is sent", async () => (await value()) === "" && (await page.locator(".row.user .chip").count()) > 0);
  await until("the turn is over", async () => (await page.locator(".session[aria-current] .status").textContent()) === "Done");
  await press("ArrowUp");
  await until("a file that was chosen comes back as a chip", async () => (await chips()) === 1);
  check("the list of files stays closed", (await page.locator(id("suggestion")).count()) === 0);
  await press("Control+z");
  await has("undo takes it out again", "");

  check("no errors in the page", errors.length === 0, errors);
} catch (error) {
  check("the run reached its end", false, String(error));
} finally {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
