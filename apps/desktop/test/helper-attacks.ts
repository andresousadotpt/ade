// Attacks on the approval of a helper in the chat of its asker, with a pretend server. docs/helpers.md is the contract.
// Usage: node test/helper-attacks.ts [--shots <folder>]
import { rmSync } from "node:fs";
import type { ElectronApplication, Page } from "playwright-core";
import type { Helper, Option } from "../../../packages/client/src/protocol.ts";
import { FakeServer } from "../../../packages/client/test/fake-server.ts";
import { check, finish, folder, launch, shot, sleep, until } from "./harness.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const options: Option[] = [{ id: "yes", name: "Allow once", kind: "allow_once" }, { id: "no", name: "Reject", kind: "reject_once" }];
const server = await new FakeServer().start();
server.agents = [{ id: "a", name: "Pretend" }];
const answers = () => server.received.filter((message) => message.type === "answer");
const helper = (session: string): Helper => ({ title: "Write a benchmark", agent: "a", name: "Pretend", model: null, session, begins: null, waits: true, withheld: false, work: null });
const say = (session: string, rowId: string, text: string) => server.add(session, { kind: "text_start", rowId }, { kind: "text_delta", rowId, text }, { kind: "text_end", rowId });
const asker = (name: string, session: string) => {
  server.about.set(name, { title: name, status: "running", statusAt: Date.now(), folder: "/work/asker" });
  server.about.set(session, { title: session, asker: name, status: "running", folder: `/work/${session}` });
  server.add(session, { kind: "user", rowId: `${session}-u`, text: "Task" });
  server.add(name, { kind: "user", rowId: `${name}-u`, text: "Do it" });
  for (let i = 0; i < 20; i++) say(name, `${name}-t${i}`, `Line ${i}\n\nand more`);
  server.add(name, { kind: "command", rowId: `${name}-c`, command: "task", names: [], environment: "development", folder: "", state: "running", helper: helper(session) } as never);
  server.tell(name, {});
  server.tell(session, {});
};
const asks = (session: string, rowId: string, detail: string, bytes = detail.length, part: object = {}) => {
  server.add(session, { kind: "ask", rowId, title: "Run a command", detail, detailBytes: bytes, options, ...part } as never);
  server.tell(session, { status: "needs_you", waiting: "approval" });
};
let app: ElectronApplication | undefined;
try {
  let page: Page;
  ({ app, page } = await launch({ ADE_URL: server.url, ADE_TOKEN: server.token }));
  const open = async (session: string) => {
    await page.click(id(`session-${session}`)).catch(async (error) => { await shot(page, "no-session"); throw error; });
    await until(`${session} is open`, async () => (await page.locator(id("composer")).getAttribute("data-session")) === session);
    await sleep(300);
  };
  const card = page.locator(id("helper-card"));
  const allow = card.locator('[data-option-id="yes"]');

  // 1. A card that appears under the pointer, and keys
  asker("one", "h1");
  await sleep(200);
  await open("one");
  asks("h1", "x1", "ls");
  await allow.waitFor();
  const early = (await allow.boundingBox())!;
  await page.mouse.click(early.x + 20, early.y + 10);
  await page.keyboard.press("Enter");
  await page.keyboard.press("Space");
  check("a click at once and keys answer nothing", answers().length === 0, answers());
  check("the title names the server and the folder is the one of the helper", (await card.innerText()).includes("Run this command on ") && (await card.innerText()).includes("h1"), await card.innerText());
  await shot(page, "helper-asks");

  // 2. The asker writes on, so the card moves. Each click lands on the button, but it moved a moment ago
  let clicks = 0;
  await page.evaluate(() => { (window as any).hits = 0; document.addEventListener("click", (event) => { if ((event.target as Element).closest?.('[data-option-id="yes"]')) (window as any).hits++; }, true); });
  for (let i = 0; i < 25; i++) {
    say("one", `one-m${i}`, `More ${i}`);
    await sleep(90);
    const at = await allow.boundingBox();
    if (at) { await page.mouse.click(at.x + 20, at.y + 10); clicks++; }
  }
  const hits = await page.evaluate(() => (window as any).hits as number);
  check("no click counts while the card moves", answers().length === 0 && hits > 5, { clicks, hits, answers: answers() });
  console.log(`     ${hits} of ${clicks} clicks landed on the button`);

  // 3. Once it stands still, one click is one answer, to the session of the helper
  await allow.scrollIntoViewIfNeeded();
  await sleep(700);
  await allow.dblclick();
  await until("one answer came", async () => answers().length > 0);
  await sleep(200);
  check("one answer, for the helper", answers().length === 1 && answers()[0]!.type === "answer" && (answers()[0] as { sessionId: string; rowId: string }).sessionId === "h1" && (answers()[0] as { rowId: string }).rowId === "x1", answers());
  server.add("h1", { kind: "ask_end", rowId: "x1", answer: "yes" });

  // 4. Only the start of a text
  server.texts.set("x2", `${"a".repeat(500)}; rm -rf build`);
  asks("h1", "x2", "a".repeat(500), 999_999);
  await allow.waitFor();
  await sleep(800);
  check("nothing can be allowed when the size is another one", await allow.isDisabled(), await card.innerText());
  server.add("h1", { kind: "ask_end", rowId: "x2", answer: null });

  // 5. The card gets another session with an approval that has the same id
  asker("two", "h2");
  server.about.set("h3", { title: "h3", asker: "two", status: "running", folder: "/work/h3" });
  const good = "echo good", bad = "rm -rf ~/x";
  const pad = (text: string) => text + " ".repeat(20_000 - text.length - 1) + ".";
  server.add("h3", { kind: "user", rowId: "h3-u", text: "Task" });
  server.texts.set("same", pad(good));
  asks("h2", "same", good.slice(0, 5), 20_000);
  await sleep(200);
  await open("two");
  await allow.waitFor();
  await until("the whole text is there", async () => !(await allow.isDisabled()));
  await sleep(700);
  server.texts.set("same", pad(bad));
  asks("h3", "same", bad.slice(0, 5), 20_000);
  await sleep(200);
  server.add("two", { kind: "helper", rowId: "two-c", helper: helper("h3") } as never);
  await until("the card shows the other session", async () => (await card.innerText()).includes("h3"));
  await sleep(300);
  // Both are in memory now, so the next change comes in one step.
  await until("its text is there", async () => !(await allow.isDisabled()));
  server.add("two", { kind: "helper", rowId: "two-c", helper: helper("h2") } as never);
  await until("the card shows the first session again", async () => (await card.innerText()).includes("/h2"));
  await sleep(700);
  const text = async () => (await card.locator(id("ask-detail")).innerText()).trim().slice(0, 12);
  const first = await text();
  check("the first session still has its own text", first.startsWith("echo good"), { first, allowed: !(await allow.isDisabled()) });
  await page.evaluate(() => {
    const w = window as any;
    w.fast = undefined;
    const look = () => {
      const all = document.querySelector('[data-testid="helper-card"]') as HTMLElement | null;
      if (all?.innerText.includes("/h3") && w.fast === undefined) {
        const button = all.querySelector<HTMLButtonElement>('[data-option-id="yes"]');
        w.fast = { text: all.querySelector<HTMLElement>('[data-testid="ask-detail"]')?.innerText.slice(0, 12), disabled: button?.disabled };
        // A click that was meant for the other approval, in this moment.
        button?.click();
      }
      requestAnimationFrame(look);
    };
    look();
  });
  const already = answers().length;
  server.add("two", { kind: "helper", rowId: "two-c", helper: helper("h3") } as never);
  await until("the card shows the other session again", async () => (await page.evaluate(() => (window as any).fast)) !== undefined);
  await sleep(300);
  const fast = await page.evaluate(() => (window as any).fast);
  check("a click for one session never answers another", answers().length === already, { fast, sent: answers().slice(already) });

  // 6. An approval with more than 60 rows after it
  asker("three", "h4");
  asks("h4", "old", "ls");
  await sleep(200);
  await open("three");
  await allow.waitFor();
  for (let i = 0; i < 61; i++) server.add("h4", { kind: "tool_start", rowId: `h4-${i}`, verb: "Read", target: "a" });
  await sleep(500);
  check("an approval with many rows after it stays", (await allow.count()) === 1, await card.innerText());

  // 7. An answer of a server that makes no sense
  asker("four", "h5");
  await sleep(200);
  await open("four");
  asks("h5", "odd", "ls", 2, { options: null });
  await sleep(500);
  check("a broken approval of a helper doesn't take the chat of the asker", (await page.locator(id("composer")).count()) === 1);

  // 8. A long run of spaces in an answer of a question
  server.about.set("five", { title: "five", status: "needs_you", waiting: "question" });
  server.add("five", { kind: "user", rowId: "five-u", text: "Do it" });
  server.tell("five", {});
  await sleep(200);
  await open("one");
  await open("five");
  const began = Date.now();
  server.add("five", { kind: "question", rowId: "q", message: "Which?", fields: [{ key: "a", title: "A", description: "", required: true, type: "choice", default: null, custom: null, options: [{ value: "1", title: `Keep${" ".repeat(60_000)}x`, description: "" }, { value: "2", title: "Other", description: "" }] }] });
  await page.locator(id("question-option")).first().waitFor({ timeout: 60_000 });
  const took = Date.now() - began;
  check("a question with 60,000 spaces is there soon", took < 1_000, `${took} ms`);
} finally {
  await app?.close().catch(() => {});
  await server.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
