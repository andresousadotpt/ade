// Three servers in one app: the one of the app, and two others on this computer, each with its own port and its own data.
// All of them are real, with a pretend agent. No real agent is started.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/servers.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { existsSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, chooseAgent, chosenAgent, finish, folder, launch, shot, sleep, typeFolder, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const PICTURE = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC", "base64");
const id = (name: string) => `[data-testid="${name}"]`;
const named = (testId: string, name: string) => `${id(testId)}[data-name="${name}"]`;
const tabOf = (tab: string) => `${id("server-tab")}[data-tab="${tab}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent()) ?? "";
/** The row of a session by its title. */
const row = (page: Page, title: string) => page.locator(".session", { has: page.locator(".title", { hasText: title }) });
const statusOf = async (page: Page, title: string) => (await row(page, title).locator(".status").textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const chat = async (page: Page) => (await page.locator(".row.text").allTextContents()).join(" ");
const openRow = async (page: Page, title: string) => {
  await row(page, title).click();
  await page.locator(`.chat h1:text-is("${title}")`).waitFor();
};
const stateOf = (page: Page, name: string) => page.locator(named("server", name)).getAttribute("data-state", { timeout: 2_000 }).catch(() => null);
const openList = async (page: Page) => {
  await page.click(id("rail-sessions"));
  await page.locator(".sessions").waitFor();
};
const openServers = async (page: Page) => {
  if ((await page.locator(id("servers")).count()) === 0) await page.click(id("rail-servers"));
  await page.click(id("servers-all"));
  await page.locator(id("servers-page")).waitFor();
};
async function say(page: Page, text: string): Promise<void> {
  await page.fill(id("composer"), text);
  await page.press(id("composer"), "Enter");
  await until(`"${text}" is sent`, async () => (await page.inputValue(id("composer"))) === "");
}
/** Starts a session in the form, on the server with this name. */
async function create(page: Page, server: string, agent: string, path: string, text: string): Promise<void> {
  await page.click(id("new-session"));
  await page.click(id("new-session-server"));
  await page.click(`${id("server-choice")}[data-value="${server}"]`);
  await until(`the agent of ${server} is there`, async () => (await chosenAgent(page)) === agent);
  await typeFolder(page, path);
  await page.fill(id("new-session-text"), text);
  await until("the form is ready", () => page.locator(id("new-session-start")).isEnabled());
  await page.click(id("new-session-start"));
  await page.locator(id("composer")).waitFor();
}

const hetzner = new Other("hetzner-1");
const mini = new Other("mac-mini");
let app: ElectronApplication | undefined;
try {
  await Promise.all([hetzner.start(), mini.start()]);
  const own = { ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") };
  let page: Page;
  ({ app, page } = await launch(own));
  const here = await page.evaluate(() => (navigator.userAgent.includes("Mac") ? "This Mac" : "This computer"));

  // Alone
  await until("the form says where it runs", async () => (await textOf(page, id("new-session-server"))) === `Runs on ${here.replace("This c", "this c")}`);
  await page.click(id("new-session-server"));
  check("the menu has this computer, and can add another one", (await page.locator(id("server-choice")).count()) === 1 && (await page.locator(id("server-choice-add")).count()) === 1);
  await page.click(id("server-choice-add"));
  await page.locator(id("add-server")).waitFor();
  await page.keyboard.press("Escape");
  await chooseAgent(page, "pretend");
  await typeFolder(page, project("storefront"));
  await page.fill(id("new-session-text"), "Say hello at home");
  await until("the form is ready", () => page.locator(id("new-session-start")).isEnabled());
  await page.click(id("new-session-start"));
  await until("a session at home ends", async () => (await statusOf(page, "Say hello at home")) === "Done");
  await openServers(page);
  check("the page has this computer", (await page.locator(id("server")).count()) === 1 && (await stateOf(page, here)) === "ready");
  await until("its numbers are there", async () => /CPU \d+%, [\d.]+ of [\d.]+ GB memory/.test(await textOf(page, id("server"))));

  // Joining with an invitation of another computer. It has not let this app in.
  await page.click(id("server-add"));
  await shot(page, "1-add-server");
  await page.click(id("add-join"));
  await page.fill(id("join-line"), "ade-1:wrong");
  await page.click(id("join-now"));
  await until("a wrong line is explained", async () => (await textOf(page, id("add-problem"))).includes("not an invitation"));
  const { invitation } = await hetzner.ask<{ invitation: string }>("POST", "/shared/invite", {});
  await page.fill(id("join-line"), invitation);
  await page.fill(id("join-name"), "This Mac");
  check("the box that opens this computer is off", !(await page.locator(id("join-control")).isChecked()));
  await shot(page, "2-use-an-invitation");
  await page.click(id("join-now"));
  await until("hetzner-1 is in the list, and has not let this app in", async () => (await stateOf(page, "hetzner-1")) === "refused");
  await page.click(named("servers-one", "hetzner-1"));
  check("its page says what to do", (await textOf(page, id("server-away"))).includes("Apps that can use it"), await textOf(page, id("server-away")));
  const me = (await home<{ me: string }>(page, "GET", "/shared")).me;
  const allowed = (await hetzner.ask<{ machines: { id: string; control: boolean }[] }>("GET", "/shared")).machines.map(({ control }) => control);
  check("joining alone opens nothing, in both directions", !allowed.includes(true) && !(await home<{ machines: { control: boolean }[] }>(page, "GET", "/shared")).machines.some(({ control }) => control));
  await hetzner.ask("POST", "/shared/control", { machine: me, allowed: true });
  await until("after a yes there, it is ready", async () => (await page.locator(named("servers-one", "hetzner-1")).textContent()) === "hetzner-1" && (await page.locator(".server-facts").count()) === 1, 30_000);
  await until("its page has its numbers", async () => !(await textOf(page, ".server-facts")).includes("…"));
  check("and its own agent", (await textOf(page, id("server-agent"))).includes("Agent of hetzner-1"));

  // Inviting another one
  await openServers(page);
  await page.click(id("server-add"));
  await page.click(id("add-invite"));
  await page.fill(id("add-address"), "https://example.com");
  await page.click(id("add-address-save"));
  check("an address must be one that works", (await textOf(page, id("add-problem"))).includes("http://"));
  const { door } = await home<{ door: number }>(page, "GET", "/shared");
  await page.fill(id("add-address"), `http://127.0.0.1:${door}`);
  await page.click(id("add-address-save"));
  await page.locator(id("invitation")).waitFor();
  check("it waits for the other computer", /Waiting for the other computer, (10:00|9:5\d) left/.test(await textOf(page, id("invitation-state"))), await textOf(page, id("invitation-state")));
  await mini.ask("POST", "/shared/join", { invitation: await textOf(page, id("invitation")), name: "mac-mini", control: true });
  await page.locator(`${id("server-added")}[data-ready="true"]`).waitFor();
  await shot(page, "3-added");
  await page.click(id("set-up-agents"));
  await until("it ends with its agents", async () => (await textOf(page, id("ready-agent"))).includes("Agent of mac-mini"));
  check("nobody knows yet whether they are signed in", (await textOf(page, id("ready-agent"))).includes("Not used here yet"), await textOf(page, id("ready-agent")));
  await shot(page, "3-agents");
  await page.click(id("ready-done"));
  await page.click(named("servers-one", "mac-mini"));
  await until("its page opens", async () => (await textOf(page, `${id("server-page")} h1`)) === "mac-mini");
  await page.click(tabOf("settings"));
  await until("its list is there", async () => (await page.locator(id("app-switch")).count()) === 2);
  check("its app is not let in here by that", (await page.locator(".switch:checked").count()) === 1);

  // One list with a session on each
  await openList(page);
  await create(page, "hetzner-1", "Agent of hetzner-1", project("acme-api"), "Say hello far away");
  await until("the answer comes from hetzner-1", async () => (await statusOf(page, "Say hello far away")) === "Done" && (await chat(page)).includes("You said: Say hello far away"));
  check("the session is there, and not at home", (await hetzner.sessions()).length === 1 && (await home<{ sessions: unknown[] }>(page, "GET", "/sessions")).sessions.length === 1);
  check("the header names its server", (await textOf(page, ".chat > header p")).startsWith("hetzner-1, "), await textOf(page, ".chat > header p"));
  await create(page, "mac-mini", "Agent of mac-mini", project("homelab"), "ask");
  await until("its approval is in the chat", async () => (await page.locator('.card[data-state="open"]').count()) === 1);
  check("one list has all of them", (await page.locator(".session").count()) === 3 && (await row(page, "ask").locator(".computer").textContent()) === "mac-mini" && (await row(page, "Say hello at home").locator(".computer").textContent()) === here);
  await openRow(page, "Say hello at home");
  check("each chat is its own", (await chat(page)).includes("Say hello at home") && !(await chat(page)).includes("far away"));
  await openRow(page, "Say hello far away");
  await say(page, "ask");
  await until("hetzner-1 waits, too", async () => (await statusOf(page, "Say hello far away")).startsWith("Approve"));

  // The keys for the next one go over all servers
  await openRow(page, "Say hello at home");
  const next = process.platform === "darwin" ? "Meta+Shift+KeyA" : "Control+Shift+KeyA";
  const title = () => textOf(page, ".chat h1");
  await page.keyboard.press(next);
  await until("the key opens the newest one", async () => (await title()) === "Say hello far away");
  await page.keyboard.press(next);
  await until("and then the one on the other server", async () => (await title()) === "ask");
  await shot(page, "4-one-list");

  // The filter
  await page.click(id("filter"));
  await page.click(`${id("filter-choice")}[data-kind="server"] >> text=hetzner-1`);
  await until("the filter shows one server", async () => (await page.locator(".session").count()) === 1 && (await textOf(page, ".filter-line")).includes("Only hetzner-1"));
  await page.click(id("filter-clear"));

  // What waits, from all servers
  await openServers(page);
  await until("both wait for the user", async () => (await page.locator(id("waiting")).count()) === 2);
  await until("they say what they want", async () => (await page.locator(id("waiting")).allTextContents()).every((text) => text.includes("wants to run cargo test")));
  check("the one that waits longest is first", (await textOf(page, id("waiting"))).includes("Agent of mac-mini wants to run cargo test --workspace") && (await textOf(page, id("waiting"))).includes("homelab on mac-mini"), await page.locator(id("waiting")).allTextContents());
  check("the list on the left counts them", (await textOf(page, named("servers-one", "mac-mini"))).includes("1 needs you"));
  await until("all three have numbers", async () => (await page.locator(id("server")).allTextContents()).every((text) => text.includes("CPU")));
  await shot(page, "5-servers");
  await page.locator(id("waiting")).first().getByRole("button").click();
  await until("Review opens that session", async () => (await title()) === "ask");

  // One slow server holds nobody up
  mini.network.late(1_500);
  await openRow(page, "Say hello at home");
  const began = Date.now();
  await say(page, "Say it quickly");
  await until("home answers while mac-mini is slow", async () => (await statusOf(page, "Say hello at home")) === "Done" && (await chat(page)).includes("Say it quickly"));
  const took = Date.now() - began;
  check("and it isn't slower for it", took < 1_500, took);
  mini.network.late(0);

  // A bad network in the middle of turns
  await openRow(page, "Say hello far away");
  const option = page.locator('.card[data-state="open"] [data-option-id="allow-once"]');
  await until("the approval stands still", async () => (await option.getAttribute("aria-disabled")) === null && (await option.isEnabled()));
  await option.click();
  await until("the answer arrives there", async () => (await statusOf(page, "Say hello far away")) === "Done");
  const key = hetzner.me;
  const before = await page.evaluate(() => window.__adeBench!.stats().reconnects);
  let drops = 0;
  while (drops < 20) {
    if ((await hetzner.sessions())[0]!.status === "done") await say(page, "burst");
    await sleep(40 + (drops * 37) % 160);
    const last = await page.evaluate(() => window.__adeBench!.stats().reconnects);
    hetzner.network.cut();
    drops++;
    await page.waitForFunction((last) => window.__adeBench!.stats().reconnects > last, last, { timeout: 30_000 });
  }
  await until("the last turn ends", async () => (await hetzner.sessions())[0]!.status === "done", 30_000);
  const there = (await hetzner.sessions())[0]!;
  await until("the app has everything", async () => (await page.evaluate((id) => window.__adeBench!.stats().lastSeq[id], `${key}~${there.id}`)) === there.lastSeq);
  const stats = await page.evaluate(() => window.__adeBench!.stats());
  check(`${drops} drops lose and repeat nothing`, stats.gaps === 0 && stats.duplicates === 0 && stats.reconnects - before >= drops, stats);

  // The speed with three servers. The middle value, because other suites can run at the same time.
  const sorted = (times: number[]) => times.sort((a, b) => a - b).map(Math.round);
  const middle = (times: number[]) => times[times.length >> 1]!;
  await say(page, "burst");
  const switched = sorted(await page.evaluate(async () => {
    const times: number[] = [];
    for (let i = 0; i < 15; i++) {
      const row = document.querySelectorAll<HTMLElement>('.session:not([aria-current="true"])')[i % 2]!;
      times.push(await new Promise<number>((done) => {
        const from = performance.now();
        const seen = new PerformanceObserver((list) => {
          const [mark] = list.getEntriesByName("ade:rows-painted");
          if (mark) { seen.disconnect(); done(mark.startTime - from); }
        });
        seen.observe({ type: "mark" });
        row.click();
      }));
      await new Promise((r) => setTimeout(r, 50));
    }
    return times;
  }));
  check("switching between sessions of three servers is fast", middle(switched) <= 100, switched);
  await page.evaluate(() => {
    const times: number[] = ((window as any).__keys = []);
    const channel = new MessageChannel();
    let from = 0;
    // The next task after a frame comes when it is drawn.
    channel.port1.onmessage = () => times.push(performance.now() - from);
    document.addEventListener("keydown", (event) => {
      from = event.timeStamp;
      requestAnimationFrame(() => channel.port2.postMessage(0));
    }, true);
  });
  await page.click(id("composer"));
  await page.keyboard.type("A message while others work", { delay: 30 });
  const keys = sorted(await page.evaluate(() => (window as any).__keys));
  check("and so is typing", keys.length > 20 && middle(keys) <= 33, keys);
  console.log(`     in ms: switching ${switched.join(" ")}, typing ${keys.join(" ")}`);
  await page.fill(id("composer"), "");

  // One that stops, and comes back
  await openRow(page, "ask");
  await mini.stop();
  await until("only its session says that it is away", async () => (await statusOf(page, "ask")) === "Reconnecting" && (await statusOf(page, "Say hello at home")) === "Done");
  check("in orange, with two arrows", (await page.locator(".session", { hasText: "ask" }).locator(".status.needs_you").count()) === 1);
  check("the composer says why nothing can be sent", (await textOf(page, '.composer-bar [role="status"]')) === "Reconnecting");
  check("the chat can still be read", (await page.locator('.card[data-state="open"]').count()) === 1);
  await openServers(page);
  check("the page says it, too", (await stateOf(page, "mac-mini")) === "reconnecting" && (await stateOf(page, "hetzner-1")) === "ready");
  await shot(page, "6-one-away");
  await openList(page);
  // The app starts while it is away.
  await page.evaluate(() => window.dispatchEvent(new Event("pagehide")));
  await sleep(300);
  await page.reload();
  await page.waitForFunction(() => window.__adeBench?.stats().connected);
  await until("after a start, its saved session is there", async () => (await page.locator(".session").count()) === 3);
  await openRow(page, "ask");
  await until("with its chat", async () => (await page.locator(".row.text, .row.user").count()) > 0);
  await mini.start();
  await until("it comes back by itself", async () => !["", "Reconnecting"].includes(await statusOf(page, "ask")) && (await textOf(page, '.composer-bar [role="status"]')) === "", 40_000);

  // A terminal, a picture and a variable go to the right one
  await openRow(page, "Say hello far away");
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  await page.keyboard.press("Alt+KeyT");
  await page.locator(".pty-screen .xterm-helper-textarea").waitFor({ state: "attached" });
  await sleep(300);
  await page.keyboard.type("pwd > where-am-i\n");
  await until("a terminal opens in the folder there", async () => existsSync(join(folder, "acme-api/where-am-i")));
  await page.click(id("close-terminal"));
  await page.click(id("new-session"));
  await page.fill(id("new-session-text"), "blocks");
  await page.setInputFiles('.new-session input[type="file"]', { name: "one.png", mimeType: "image/png", buffer: PICTURE });
  await page.locator('.attached li[data-state="ready"]').waitFor();
  await page.click(id("new-session-server"));
  const other = (await textOf(page, `${id("new-session-server")} .cut`)) === "Runs on mac-mini" ? "hetzner-1" : "mac-mini";
  const choice = (name: string) => page.locator(`${id("server-choice")}[data-value="${name}"]`).textContent();
  await until("the menu says how each server is", async () => /^hetzner-11 session, \d+(\.\d)? GB memory freeReady$/.test((await choice("hetzner-1")) ?? ""));
  await shot(page, "7a-server-menu");
  await page.click(`${id("server-choice")}[data-value="${other}"]`);
  // The picture goes to that server, too. Before the form knows the choice, it still looks ready.
  await until("the form has the other server", async () => (await textOf(page, `${id("new-session-server")} .cut`)) === `Runs on ${other}`);
  await page.locator('.attached li[data-state="ready"]').waitFor();
  check("another server brings its own last folder", (await textOf(page, id("folder"))) === (other === "mac-mini" ? "homelab" : "acme-api"), await textOf(page, id("folder")));
  await shot(page, "7-new-session");
  await until("the form is ready", () => page.locator(id("new-session-start")).isEnabled());
  await page.click(id("new-session-start"));
  await until("the picture is where the session is", async () => (await chat(page)).includes("image/png"));
  await page.click(id("rail-servers"));
  await page.click(id("servers-environment"));
  await page.click(id("variable-add"));
  await page.click(id("variable-project"));
  await page.click(`${id("variable-project-choice")}[data-value="acme-api"]`);
  await page.locator(`${named("variable-on", "hetzner-1")} input[type="checkbox"]`).click();
  await page.fill(id("variable-name"), "DATABASE_URL");
  await page.fill(id("variable-value"), "postgres://localhost/acme");
  await page.click(id("variable-save"));
  await until("the variable is on the page", async () => (await page.locator(named("variable", "DATABASE_URL")).count()) === 1);
  await shot(page, "8-environment");
  const names = async (from: Promise<{ variables: { name: string }[] }>) => (await from).variables.map(({ name }) => name).join();
  check("only that server has it", (await names(hetzner.ask("GET", "/variables"))) === "DATABASE_URL" && (await names(mini.ask("GET", "/variables"))) === "" && (await names(home(page, "GET", "/variables"))) === "");

  // The own switch, and removing
  await page.click(named("servers-one", "hetzner-1"));
  await until("the page has everything", async () => !(await textOf(page, ".server-facts")).includes("…"));
  await until("its sessions say what they use", async () => /, [\d.]+ [MG]B memory/.test(await textOf(page, id("server-session"))));
  await shot(page, "9-one-server");

  // Its tabs
  await page.click(tabOf("projects"));
  await until("its projects are there", async () => (await page.locator(named("server-project", "acme-api")).count()) === 1);
  await shot(page, "9-projects");
  await page.click(`${named("server-project", "acme-api")} ${id("project-session")}`);
  await until("a new session begins in that folder", async () => (await page.locator(id("new-session-server")).textContent())!.includes("hetzner-1") && (await page.locator(".new-session").textContent())!.includes("acme-api"));
  await openServers(page);
  await page.click(named("servers-one", "hetzner-1"));
  await page.click(tabOf("apps"));
  await until("no app is connected there", async () => (await textOf(page, id("server-page"))).includes("No app is connected on hetzner-1"));
  await page.click(tabOf("ports"));
  await until("its own ports are there", async () => (await page.locator(id("server-port"), { hasText: "ADE's server" }).count()) > 0);
  await shot(page, "9-ports");

  // A terminal there, without a session. It goes on behind other pages.
  await page.click(tabOf("overview"));
  await page.click(id("server-terminal"));
  const pty = page.locator(".pty:not([hidden])");
  await pty.waitFor();
  await pty.locator("textarea").focus();
  const proof = join(folder, "terminal-proof");
  await page.keyboard.type(`echo abc > '${proof}'\n`);
  await until("the shell there did it", async () => existsSync(proof) && readFileSync(proof, "utf8") === "abc\n");
  await page.keyboard.press("Escape");
  check("Escape belongs to the terminal", (await page.locator(id("server-page")).count()) === 1);
  await shot(page, "9-terminal");
  // The shell takes Escape and the next letter as one key.
  await page.keyboard.press("Control+C");
  await page.keyboard.type("proof=still-here\n");
  await page.click(named("servers-one", "mac-mini"));
  await until("another server has its own", async () => (await page.locator(".pty:not([hidden])").count()) === 0);
  await openList(page);
  await openServers(page);
  await page.click(named("servers-one", "hetzner-1"));
  await pty.waitFor();
  await pty.locator("textarea").focus();
  await page.keyboard.type(`echo $proof > '${proof}'\n`);
  await until("it is the same shell as before", async () => readFileSync(proof, "utf8") === "still-here\n");
  await page.click(id("close-terminal"));
  await until("closing it closes the panel", async () => (await page.locator(id("close-terminal")).count()) === 0);

  await page.click(tabOf("settings"));
  await page.locator(id("app-switch")).first().waitFor();
  const switchOf = (name: string) => page.locator(`${named("app-switch", name)} .switch`);
  await switchOf("mac-mini").click();
  const question = await textOf(page, id("let-in"));
  const digits = ((await hetzner.ask("GET", "/shared")) as { machines: { name: string; id: string }[] }).machines.find(({ name }) => name === "mac-mini")!.id.slice(0, 16);
  check("before an app is let in, its key is there to compare", question.replaceAll(" ", "").includes(digits), question);
  await shot(page, "9-let-in");
  await page.click(id("let-in-sure"));
  await until("then it is let in", () => switchOf("mac-mini").isChecked());
  await switchOf("This Mac").click();
  await page.click(id("lock-out-sure"));
  await until("without the right, it ends at once", async () => (await page.locator(named("servers-one", "hetzner-1")).textContent()) === "hetzner-1No access", 30_000);
  check("the no of this app itself is no error", (await page.locator(`${id("server-apps")} [role="alert"]`).count()) === 0);
  // A picture in the form waits for a server that goes away.
  await openList(page);
  await page.click(id("new-session"));
  await page.click(id("new-session-server"));
  await page.click(`${id("server-choice")}[data-value="hetzner-1"]`);
  await page.setInputFiles('.new-session input[type="file"]', { name: "one.png", mimeType: "image/png", buffer: PICTURE });
  await page.locator('.attached li:not([data-state="ready"])').waitFor();
  await openList(page);
  check("its saved sessions stay until it is removed", (await page.locator(".session", { hasText: "hetzner-1" }).count()) > 0);
  await openServers(page);
  await page.locator(named("server", "hetzner-1")).locator(id("server-menu")).click();
  await page.click(id("server-remove"));
  await page.check(id("remove-retire"));
  await page.click(id("remove-next"));
  await page.locator(id("remove-server-sure")).waitFor();
  await shot(page, "10-remove");
  await page.click(id("remove-server-sure"));
  await until("it is gone from the list", async () => (await page.locator(id("server")).count()) === 2);
  await openList(page);
  await until("and so are its sessions", async () => (await page.locator(".session", { hasText: "hetzner-1" }).count()) === 0);
  await page.click(id("new-session"));
  await page.locator('.attached li[data-state="ready"]').waitFor();
  check("the picture in the form goes to the next server", true);
  await until("nothing of it is saved here", async () => !(await page.evaluate(async () => [...(await indexedDB.databases()).map(({ name }) => name), JSON.stringify(localStorage)].join(" "))).includes(key));
  check("nothing was deleted there", (await hetzner.sessions()).length > 0);
  await openServers(page);
  await page.click(named("servers-one", here));
  await page.click(tabOf("settings"));
  await page.click(id("group-leave"));
  await page.click(id("group-leave-sure"));
  await until("after leaving, this computer is alone", async () => (await page.locator(id("servers-one")).count()) === 1);
} catch (error) {
  check("the run reached its end", false, String(error));
  const [page] = app?.windows() ?? [];
  if (page) await shot(page, "servers-failed").catch(() => {});
} finally {
  await app?.close().catch(() => {});
  for (const other of [hetzner, mini]) {
    other.network?.close();
    await other.stop();
  }
  rmSync(folder, { recursive: true, force: true });
}
finish();
