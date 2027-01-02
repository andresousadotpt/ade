// Attacks from the review of approvals above the composer, and of its field, on a phone. docs/phone.md is the contract.
// Everything is made up: a pretend server, and a window of the size of a phone.
// Usage: node test/answer-attacks.ts [--shots <folder>] [--only <part of a name>]
import { rmSync } from "node:fs";
import { join } from "node:path";
import { _electron, type CDPSession, type Page } from "playwright-core";
import type { Option } from "../../../packages/client/src/protocol.ts";
import { PhoneDoor } from "../../../packages/client/test/fake-phone-door.ts";
import { FakeServer } from "../../../packages/client/test/fake-server.ts";
import { check, finish, folder, root, shot, sleep, until } from "./harness.ts";

const at = process.argv.indexOf("--only");
const only = at > 0 ? process.argv[at + 1]! : "";
const id = (name: string) => `[data-testid="${name}"]`;
const CARD = ".chat > .card";
const OPTIONS: Option[] = [{ id: "yes", name: "Allow once", kind: "allow_once" }, { id: "no", name: "Reject", kind: "reject_once" }];

const server = await new FakeServer().start();
const door = await new PhoneDoor(server, join(root, "packages/ui/phone/dist")).start();
server.agents = [{ id: "one", name: "Example Agent" }];
const electron = (await import("electron")).default as unknown as string;
const app = await _electron.launch({ executablePath: electron, args: [join(root, "apps/desktop/test/phone-window.cjs")], env: { ...(process.env as Record<string, string>), ADE_USER_DATA: join(folder, "phone") } });
const page: Page = await app.firstWindow();
page.setDefaultTimeout(4_000);
const devtools: CDPSession = await page.context().newCDPSession(page);
const size = (width: number, height: number) => devtools.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2.625, mobile: true });
await size(412, 915);
await devtools.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
await page.addInitScript(() => { localStorage.setItem("ade:bench", "1"); localStorage.setItem("ade:notices-asked", "1"); });

const ask = (session: string, rowId: string, detail = "git status") => server.add(session, { kind: "ask", rowId, title: "Run a command", detail, detailBytes: Buffer.byteLength(detail), options: OPTIONS });
const needs = (session: string, more = {}) => server.tell(session, { status: "needs_you", waiting: "approval", ...more });
const sent = (session: string) => server.received.filter((m) => "sessionId" in m && m.sessionId === session && !["subscribe", "unsubscribe"].includes(m.type));
const given = (session: string) => sent(session).map((m) => (m.type === "answer" ? `${m.rowId} ${m.optionId}` : m.type)).join(", ");
const soon = (what: () => boolean | Promise<boolean>, ms = 1_500) => (async () => {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(25)) if (await what()) return true;
  return false;
})();
const still = () => until("the buttons count", async () => (await page.locator(`${CARD} button[aria-disabled]`).count()) === 0 && (await page.locator(CARD).count()) === 1, 3_000);
const write = async (text: string) => { await page.locator(id("composer")).focus(); await page.keyboard.type(text); };

/** Each one has a session of its own. */
const attacks: [name: string, run: (session: string) => Promise<void>][] = [
  ["a card says when its box has more", async (session) => {
    // Lines break at words, and the guess counts characters. The last lines are what counts.
    const command = `${"abcdefghijklmnopqrstu ".repeat(13)}; rm -rf /x`;
    needs(session);
    ask(session, "long", command);
    await page.locator(CARD).waitFor();
    await still();
    await shot(page, "box-has-more");
    const box = await page.locator(`${CARD} .ask-detail`).evaluate((e) => ({ hidden: e.scrollHeight - e.clientHeight, lines: Math.round((e.scrollHeight - e.clientHeight) / Number.parseFloat(getComputedStyle(e).lineHeight)) }));
    const [notes, off] = [await page.locator(`${CARD} ${id("ask-size")}`).count(), await page.locator(`${CARD} [data-option-id="yes"]`).isDisabled()];
    check("a box that hides lines says so, or nothing can be allowed", box.hidden <= 2 || notes > 0 || off, { ...box, notes, canAllow: !off });
  }],
  ["an open proposal does not hide an approval", async (session) => {
    server.add(session, { kind: "proposal", rowId: "p", what: "request", title: "Fix it", text: "It is fixed", to: "", commentId: null, item: null } as never);
    needs(session);
    ask(session, "later", "git push");
    check("the approval after it can be answered on the phone", await soon(async () => (await page.locator(`${CARD} [data-option-id="no"]`).count()) === 1), { chat: await page.locator(".row .waiting").allTextContents() });
    await shot(page, "behind-a-proposal");
  }],
  ["a request for a secret does not hide an approval", async (session) => {
    server.add(session, { kind: "secret", rowId: "v", name: "DATABASE_URL", reason: "x", usedFor: null, environment: null, project: "demo" } as never);
    needs(session);
    ask(session, "later", "git push");
    check("the approval after a secret can be answered on the phone", await soon(async () => (await page.locator(`${CARD} [data-option-id="no"]`).count()) === 1));
  }],
  ["words for an approval that is over stop nothing", async (session) => {
    server.busy.add(session);
    needs(session, { steers: false });
    ask(session, "first");
    await page.locator(CARD).waitFor();
    // Made up. It only has the form of a key.
    await write(`Use ${["sk", "test", "madeupmadeup1234"].join("_")} for it`);
    await page.locator(id("instead")).waitFor();
    await page.click(id("send"));
    await page.locator(id("key-send")).waitFor();
    // Somebody allows it on the computer, and the agent goes on with something else.
    server.add(session, { kind: "ask_end", rowId: "first", answer: "yes" });
    server.tell(session, { status: "running", waiting: null });
    await until("the card is gone", async () => (await page.locator(CARD).count()) === 0);
    await page.click(id("key-send"));
    await until("the text is sent", async () => sent(session).some((m) => m.type === "prompt"));
    await sleep(300);
    check("the agent is not stopped for an approval that is over", !sent(session).some((m) => m.type === "waiting_now"), given(session));
  }],
  ["words for one approval leave the other one", async (session) => {
    server.busy.add(session);
    needs(session, { steers: false });
    ask(session, "first", "git status");
    ask(session, "second", "git push");
    await page.locator(CARD).waitFor();
    await write("Only look at it");
    const says = await page.locator(id("instead")).textContent();
    await page.click(id("send"));
    await until("the text is sent", async () => sent(session).some((m) => m.type === "prompt"));
    await sleep(300);
    // `waiting_now` stops the turn of an agent that can't read in between, and that ends every approval.
    check("only this approval is refused", given(session).includes("first no") && !given(session).includes("waiting_now"), { says, sent: given(session) });
  }],
  ["nothing is answered by itself after a lost connection", async (session) => {
    needs(session, { steers: true });
    ask(session, "first");
    await page.locator(CARD).waitFor();
    await write("Something else");
    server.tamper = () => [];
    await page.click(id("send"));
    await until("the text is sent", async () => sent(session).some((m) => m.type === "prompt"));
    const hellos = () => server.received.filter((m) => m.type === "hello").length;
    const before = hellos();
    server.tamper = (events) => events;
    door.wire.cut();
    await until("it connects again", async () => hellos() > before);
    await sleep(800);
    check("no answer goes out after the connection came back", !sent(session).some((m) => m.type === "answer"), given(session));
  }],
  ["leaving the session does not lose the no", async (session) => {
    needs(session, { steers: true });
    ask(session, "first");
    await page.locator(CARD).waitFor();
    await write("Something else");
    const held: (() => void)[] = [];
    server.tamper = (events) => { held.push(() => server.send({ type: "events", sessionId: session, events })); return []; };
    await page.click(id("send"));
    await until("the text is sent", async () => sent(session).some((m) => m.type === "prompt"));
    server.tamper = (events) => events;
    await page.click(id("back"));
    for (const go of held) go();
    check("the approval is refused, as the field said", await soon(() => given(session).includes("first no")), given(session));
    await page.click(id(`session-${session}`));
  }],
  ["long paths do not push the card away", async (session) => {
    const path = (n: number) => `src/${`${n}-${"deep-folder-".repeat(12)}/`.repeat(5)}.env`;
    server.tell(session, { exposed: { files: [1, 2, 3].map((n) => ({ path: path(n), names: ["DATABASE_URL"] })), more: 0 } });
    needs(session);
    ask(session, "first");
    await page.locator(CARD).waitFor();
    await sleep(200);
    await shot(page, "long-paths");
    const place = await page.evaluate(() => ({ card: document.querySelector(".chat > .card")!.clientHeight, composer: document.querySelector(".composer")!.getBoundingClientRect().bottom, screen: innerHeight }));
    check("the card keeps room for its buttons", place.card >= 150 && place.composer <= place.screen, place);
  }],
  ["a small phone upright keeps the card", async (session) => {
    await size(360, 640);
    needs(session);
    await page.locator(id("composer")).focus();
    await size(360, 370);
    await sleep(300);
    ask(session, "unseen", "git push --force");
    await page.locator(CARD).waitFor({ state: "attached" });
    await sleep(200);
    check("upright with the keyboard, the card can be seen", await page.locator(CARD).isVisible(), await page.evaluate(() => [innerWidth, innerHeight]));
    await write("One more thing");
    await sleep(100);
    await shot(page, "small-upright");
    const place = await page.evaluate((card) => ({ card: document.querySelector(card)!.getBoundingClientRect().height, below: document.querySelector(".composer")!.getBoundingClientRect().bottom, screen: innerHeight }), CARD);
    check("the card and the whole field have room there", place.card >= 130 && place.below <= place.screen, place);
    const shown = await page.locator(CARD).isVisible();
    check("an approval that was never in view is not refused by a message", shown || (await page.locator(id("instead")).count()) === 0, { shown, field: await page.locator(id("instead")).allTextContents() });
    await size(412, 915);
  }],
  ["half of the screen for another app keeps the card", async (session) => {
    needs(session);
    await page.evaluate(() => (document.activeElement as HTMLElement).blur());
    ask(session, "first");
    await page.locator(CARD).waitFor();
    // No field has the focus, so there is no keyboard.
    await size(412, 450);
    await sleep(300);
    check("without a keyboard, the card can be seen", await page.locator(CARD).isVisible(), await page.evaluate(() => [innerWidth, innerHeight, document.documentElement.className, document.activeElement?.tagName]));
  }],
  ["an image goes with the answer, or the field does not promise it", async (session) => {
    needs(session, { waiting: "question" });
    server.add(session, { kind: "question", rowId: "q", message: "", fields: [{ key: "where", title: "Where?", description: "", required: true, type: "choice", options: [{ value: "a", title: "Here", description: "" }], default: null, custom: "own" }] } as never);
    await page.locator(id("question")).waitFor();
    await until("the field is for the answer", async () => (await page.locator(id("composer")).getAttribute("placeholder")) === "Or type your own answer");
    await page.evaluate(async () => {
      const canvas = Object.assign(document.createElement("canvas"), { width: 40, height: 40 });
      const blob = await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!)));
      const data = new DataTransfer();
      data.items.add(new File([blob], "a.png", { type: "image/png" }));
      document.querySelector('[data-testid="composer"]')!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    });
    await until("the image is attached", async () => (await page.locator(".attached li").count()) === 1);
    await sleep(300);
    const says = await page.locator(id("composer")).getAttribute("placeholder");
    await write("Over there");
    await page.click(id("send"));
    await until("something is sent", async () => sent(session).length > 0);
    check("the text answers the question", sent(session)[0]!.type === "reply" || says !== "Or type your own answer", { says, sent: given(session) });
  }],
  ["own answers go to their question, and once", async (session) => {
    needs(session, { waiting: "question" });
    const field = (key: string) => ({ key, title: `About ${key}?`, description: "", required: true, type: "choice", options: [{ value: "a", title: "Here", description: "" }], default: null, custom: "own" });
    await write("Begun before");
    server.add(session, { kind: "question", rowId: "q", message: "", fields: [field("one"), field("two")] } as never);
    await page.locator(id("question")).waitFor();
    await page.click(id("send"));
    await until("words from before are a message", async () => given(session) === "prompt");
    await until("the field is empty", async () => (await page.inputValue(id("composer"))) === "");
    await write("First");
    // Two touches in the same moment.
    await page.evaluate(() => { const send = document.querySelector<HTMLElement>('[data-testid="send"]')!; send.click(); send.click(); });
    await write("Second");
    await page.click(id("send"));
    await until("the answer is sent", async () => given(session).includes("reply"));
    await sleep(200);
    const reply = sent(session).filter((m) => m.type === "reply");
    check("it held: own answers go to their question, and once", given(session) === "prompt, reply" && JSON.stringify((reply[0] as { content?: unknown }).content) === '{"one":"First","two":"Second"}', sent(session));
  }],
  ["hidden characters in a title are shown", async (session) => {
    // As an agent of another server can send it.
    server.tell(session, { title: "Fix \u202Enigol eht", status: "done" });
    await sleep(200);
    const head = await page.locator(".chat > header h1").textContent();
    await page.click(id("back"));
    const row = await page.locator(`${id(`session-${session}`)} .title`).textContent();
    await page.click(id(`session-${session}`));
    check("a title shows its hidden characters", !head!.includes("\u202E") && !row!.includes("\u202E"), { head: escape(head!), row: escape(row!) });
  }],
  ["a touch during or right after a scroll in the card does not count", async (session) => {
    needs(session);
    // Another width, or the page takes the lost height for a keyboard.
    await size(430, 430);
    ask(session, "first", "echo step\n".repeat(60));
    await page.locator(CARD).waitFor();
    await still();
    const clicked = await page.evaluate(async () => {
      const card = document.querySelector<HTMLElement>(".chat > .card")!;
      const before = card.scrollTop;
      card.scrollTop = card.scrollHeight;
      await new Promise(requestAnimationFrame);
      card.querySelector<HTMLElement>('[data-option-id="yes"]')!.click();
      return card.scrollTop - before;
    });
    await sleep(200);
    check("it held: a touch right after a scroll in the card", clicked > 0 && given(session) === "", { clicked, sent: given(session) });
    await size(412, 915);
  }],
];

try {
  attacks.forEach((_, i) => server.add(`s${i}`, { kind: "user", rowId: "u1", text: `Session ${i}` }));
  await page.goto(door.address);
  await page.fill(id("code"), door.newCode().code);
  await page.click(id("connect"));
  await page.locator(id("sessions")).waitFor();
  for (const [i, [name, run]] of attacks.entries()) {
    if (!name.includes(only)) continue;
    await page.click(id(`session-s${i}`));
    await page.locator(id("composer")).waitFor();
    await sleep(150);
    await run(`s${i}`).catch((error: unknown) => check(name, false, String(error).slice(0, 400)));
    server.tamper = (events) => events;
    await size(412, 915);
    await page.click(id("back")).catch(() => {});
    await page.locator(id("sessions")).waitFor();
  }
} catch (error) {
  check("the attacks finished", false, String(error));
} finally {
  await app.close().catch(() => {});
  await door.stop();
  await server.stop();
}
rmSync(folder, { recursive: true, force: true });
finish();
