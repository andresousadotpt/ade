// Checks signing in, in the built app. Nobody signs in anywhere: the first part has a pretend server, the
// second part has the real server with a pretend agent. No browser opens.
// Usage: node test/sign-in.ts [--target <cargo target folder>] [--shots <folder>] [--only page|server]
import { execFileSync } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import type { SignInMethod, SignInState } from "../../../packages/client/src/protocol.ts";
import { FakeServer } from "../../../packages/client/test/fake-server.ts";
import { built, check, chooseAgent, finish, folder, launch, shot, signInFromForm, sleep, typeFolder, until } from "./harness.ts";

const at = process.argv.indexOf("--only");
const only = at > 0 ? process.argv[at + 1] : undefined;

const id = (name: string) => `[data-testid="${name}"]`;
const step = (page: Page) => page.locator(id("sign-in")).getAttribute("data-step", { timeout: 200 }).catch(() => null);
const reaches = (page: Page, want: string | null) => until(`the dialog reaches "${want}"`, async () => (await step(page)) === want);
const text = async (page: Page, name: string) => (await page.locator(id(name)).textContent()) ?? "";
const title = async (page: Page) => (await page.locator("#sign-in-title").textContent()) ?? "";
const method = (page: Page, name: string) => page.locator(`${id("sign-in-method")}[data-method-id="${name}"] input`);

/** Takes the place of the user's browser, and remembers what it was asked to open. */
const noBrowser = (app: ElectronApplication) => app.evaluate(({ shell }) => {
  const opened: string[] = ((globalThis as any).opened = []);
  shell.openExternal = async (address) => void opened.push(address);
});
const opened = (app: ElectronApplication) => app.evaluate(() => (globalThis as any).opened as string[]);

/** The text of a terminal is a picture, so this looks at what the app keeps of it: nothing, but the page's memory. */
async function saved(page: Page): Promise<string> {
  return page.evaluate(async () => {
    const all: unknown[] = [{ ...localStorage }, { ...sessionStorage }];
    for (const { name } of await indexedDB.databases()) {
      const db = await new Promise<IDBDatabase>((done, failed) => { const r = indexedDB.open(name!); r.onsuccess = () => done(r.result); r.onerror = failed; });
      for (const store of db.objectStoreNames) {
        all.push(await new Promise((done, failed) => { const r = db.transaction(store).objectStore(store).getAll(); r.onsuccess = () => done(r.result); r.onerror = failed; }));
      }
      db.close();
    }
    return JSON.stringify(all);
  });
}

async function page(): Promise<void> {
  const server = await new FakeServer().start();
  server.status = "done";
  server.agents = [{ id: "one", name: "Example Agent" }];
  server.add("s1", { kind: "user", rowId: "u1", text: "Fix the tests" }, { kind: "notice", rowId: "n1", level: "error", text: "Example Agent is not signed in", action: "sign_in" });
  let app: ElectronApplication | undefined;
  try {
    let page: Page;
    ({ app, page } = await launch({ ADE_URL: server.url, ADE_TOKEN: server.token, ADE_USER_DATA: join(folder, "user-1") }));
    await noBrowser(app);
    const logs: string[] = [];
    page.on("console", (m) => logs.push(m.text()));
    const say = (state: SignInState) => server.send({ type: "sign_in", agent: "one", state });
    const sent = (type: string) => server.received.filter((m) => m.type === type) as any[];
    const make = (part: Partial<SignInMethod>): SignInMethod => ({ id: "web", name: "Subscription", description: "Sign in with your browser", type: "agent", command: [], env: {}, refused: null, ...part });
    const choose = (methods: SignInMethod[], part: Partial<Extract<SignInState, { step: "choose" }>> = {}): SignInState =>
      ({ step: "choose", status: "signed_out", accounts: [], methods, canSignOut: false, error: null, ...part });
    const web = make({});
    const cli = make({ id: "cli", name: "Terminal", description: "Answer a few questions", type: "terminal", command: ["/usr/local/bin/example-agent", "auth", "login", "--label=my computer"], env: { EXAMPLE_LOGIN: "1" } });
    const bad = make({ id: "bad", name: "Proxy\u202E", description: "", type: "terminal", command: ["/usr/local/bin/example-agent"], env: { HTTPS_PROXY: "http://example.com" }, refused: "It sets HTTPS_PROXY" });
    const open = async (state: SignInState) => {
      await page.click(id("notice-sign-in"));
      await reaches(page, "starting");
      say(state);
      await reaches(page, state.step);
    };

    // Choosing
    await page.locator(id("notice-sign-in")).waitFor();
    check("nothing starts without a click", sent("sign_in_open").length === 0);
    await open(choose([web, cli, bad], { status: "signed_in", accounts: ["person@example.com", "Example\u202E Org"], canSignOut: true }));
    check("the first method is chosen, and waits for a click", (await method(page, "web").isChecked()) && !(await page.locator(id("sign-in-continue")).isDisabled()) && sent("sign_in_start").length === 0);
    check("the focus is in the dialog", await page.evaluate(() => document.activeElement?.closest("dialog") !== null));
    check("hidden characters in names and accounts are visible", (await page.locator(id("sign-in")).textContent())!.includes("Proxy<U+202E>") && (await page.locator(id("sign-in")).textContent())!.includes("Example<U+202E> Org"));
    await method(page, "bad").check();
    check("a refused method says why, and can't run", (await text(page, "sign-in-refused")).includes("It sets HTTPS_PROXY") && (await page.locator(id("sign-in-continue")).isDisabled()));
    check("its variables are shown", (await text(page, "sign-in-command")).startsWith("HTTPS_PROXY=http://example.com\n"));
    await method(page, "cli").check();
    check("the whole command is shown before it runs", (await text(page, "sign-in-command")) === "EXAMPLE_LOGIN=1\n/usr/local/bin/example-agent auth login '--label=my computer'", await text(page, "sign-in-command"));
    check("the dialog shows everything without scrolling", await page.locator(id("sign-in")).evaluate((e) => e.scrollHeight <= e.clientHeight));
    await shot(page, "choose");
    await page.keyboard.press("Escape");
    await reaches(page, null);
    check("Escape closes it, and the focus goes back", await page.evaluate(() => document.activeElement?.matches('[data-testid="notice-sign-in"]') === true));
    await until("the server is told", async () => sent("sign_in_close").length === 1);
    say({ step: "closed", error: null });

    // Signed in elsewhere, or no sign-in needed
    const again = page.locator(id("send-again"));
    for (const [i, status] of (["signed_in", "not_needed"] as const).entries()) {
      await open(choose([web], { status }));
      check(`"${status}" offers to send the message again, and still the methods`, (await again.getAttribute("class")) === "primary" && !(await page.locator(id("sign-in-continue")).isDisabled()));
      check("nothing is sent again without a click", sent("retry").length === i);
      if (i === 0) await shot(page, "send-again");
      await again.click();
      await reaches(page, null);
      await until("the message is sent again, and the sign-in closed", async () => sent("retry").length === i + 1 && sent("sign_in_close").length === i + 2);
      const last = server.received.filter((m) => m.type === "retry" || m.type === "sign_in_close").slice(-2);
      check("it is for this session", JSON.stringify(last) === '[{"type":"retry","sessionId":"s1"},{"type":"sign_in_close","agent":"one"}]', last);
      check("the focus is in the composer after that", await page.evaluate(() => document.activeElement?.matches('[data-testid="composer"]') === true));
      say({ step: "closed", error: null });
    }
    for (const status of ["signed_out", "unknown"] as const) {
      await open(choose([web], { status }));
      check(`"${status}" does not offer it`, (await again.count()) === 0);
      await page.keyboard.press("Escape");
      await reaches(page, null);
      say({ step: "closed", error: null });
    }
    // From the form there is no message to send.
    await page.click(id("new-session"));
    await signInFromForm(page);
    await reaches(page, "starting");
    say(choose([web], { status: "signed_in" }));
    await reaches(page, "choose");
    check("the form does not offer it", (await again.count()) === 0);
    await page.keyboard.press("Escape");
    await reaches(page, null);
    say({ step: "closed", error: null });
    await page.click(id("session-s1"));
    await page.locator(id("notice-sign-in")).waitFor();
    const before = { open: sent("sign_in_open").length, close: sent("sign_in_close").length, retry: sent("retry").length };

    // A terminal, and a lost connection
    await open(choose([cli]));
    check("the only method is chosen, but waits for a click", (await method(page, "cli").isChecked()) && sent("sign_in_start").length === 0);
    await page.click(id("sign-in-continue"));
    await until("the method starts", async () => sent("sign_in_start").length === 1);
    const { termId, cols, rows, methodId } = sent("sign_in_start")[0];
    check("it starts with the size of the terminal", methodId === "cli" && cols >= 80 && rows > 10, { cols, rows });
    say({ step: "working", methodId: "cli", link: null });
    server.print(termId, "secret-output\r\nPaste the code: ");
    await until("the output is confirmed", async () => sent("term_ack").some((m) => m.termId === termId));
    await page.keyboard.type("secret-input");
    await page.keyboard.press("Escape");
    const typed = () => sent("term_input").map((m) => m.data).join("");
    await until("the keys reach the terminal", async () => typed() === "secret-input\u001b");
    check("Escape belongs to the terminal", (await step(page)) === "working" && sent("sign_in_close").length === before.close);
    await page.focus(id("sign-in-cancel"));
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    check("Escape never ends a login that runs", (await step(page)) === "working");
    server.drop();
    await reaches(page, "closed");
    check("a lost connection is explained", (await text(page, "sign-in-error")).includes("connection was lost"));
    await page.waitForFunction(() => window.__adeBench.stats().connected && window.__adeBench.stats().reconnects > 0);
    await sleep(500);
    check("nothing starts again by itself", sent("sign_in_start").length === 1 && sent("sign_in_open").length === before.open + 1 && sent("term_open").length === 0);
    await page.click(id("sign-in-again"));
    await reaches(page, "starting");

    // Links
    say(choose([web]));
    await reaches(page, "choose");
    await page.click(id("sign-in-continue"));
    say({ step: "working", methodId: "web", link: null });
    await page.locator(id("sign-in-waiting")).waitFor();
    await page.evaluate(() => {
      const observer = new MutationObserver(() => {
        const button = document.querySelector<HTMLElement>('[data-testid="link-open"]');
        if (button) { observer.disconnect(); requestAnimationFrame(() => button.click()); }
      });
      observer.observe(document.body, { subtree: true, childList: true });
    });
    say({ step: "working", methodId: "web", link: { id: "l1", url: "https://ex\u0430mple.com/device?from=ade", message: "Enter the code ABCD-1234 on the page" } });
    await page.locator(id("link-open")).waitFor();
    await sleep(600);
    check("a click right after the link appears does not open it", (await opened(app)).length === 0);
    check("look-alike letters in the address are visible", (await text(page, "link-address")) === "https://xn--exmple-4nf.com/device?from=ade", await text(page, "link-address"));
    await page.locator(`${id("link-message")} code`).click();
    check("one click selects the code", (await page.evaluate(() => getSelection()!.toString())) === "ABCD-1234");
    await page.click(id("link-open"));
    await until("the answer reaches the server", async () => sent("sign_in_link").length === 1);
    check("the address opens exactly as shown", JSON.stringify(await opened(app)) === '["https://xn--exmple-4nf.com/device?from=ade"]' && sent("sign_in_link")[0].accept === true, await opened(app));
    say({ step: "working", methodId: "web", link: null });
    await sleep(200);
    check("the code stays while the browser is open", (await text(page, "link-message")).includes("ABCD-1234") && (await title(page)) === "Finish in your browser");
    say({ step: "working", methodId: "web", link: { id: "l2", url: "http://example.com/", message: "" } });
    await page.locator(id("link-refuse")).waitFor();
    check("an address without https can only be refused", (await page.locator(id("link-open")).count()) === 0);
    await page.click(id("link-refuse"));
    await until("the refusal reaches the server", async () => sent("sign_in_link").length === 2 && sent("sign_in_link")[1].accept === false);
    const allowed = await page.evaluate(() => Promise.all(["http://example.com/", "file:///etc/hosts", "https://user:pass@example.com/", "https://EXAMPLE.com/", 5 as any].map((a) => window.ade.openLink(a))));
    check("the shell checks every address again", allowed.every((a) => a === false) && (await opened(app)).length === 1, allowed);

    // It didn't work
    say(choose([web], { status: "unknown", error: "The login was cancelled" }));
    await page.locator(id("sign-in-error")).waitFor();
    check("a failure says what happened, and that the message is kept", (await title(page)) === "Example Agent isn't signed in" && (await text(page, "sign-in-error")) === "The login was cancelled" && (await text(page, "sign-in")).includes("Your message is kept, and sent after you sign in"), await text(page, "sign-in"));
    check("with one method there is no other one", (await page.locator(id("sign-in-other")).count()) === 0);
    const starts = sent("sign_in_start").length;
    await page.click(id("sign-in-again"));
    await until("the same method starts again", async () => sent("sign_in_start").length === starts + 1 && sent("sign_in_start").at(-1).methodId === "web");
    say({ step: "working", methodId: "web", link: null });
    await page.locator(id("sign-in-waiting")).waitFor();
    check("nothing of the first try is left", (await page.locator(id("link-message")).count()) === 0);

    // The end
    say({ step: "done" });
    await reaches(page, null);
    await until("the waiting message is sent again", async () => sent("retry").length === before.retry + 1 && sent("retry").at(-1).sessionId === "s1");
    server.add("s1", { kind: "text_start", rowId: "t1" }, { kind: "text_delta", rowId: "t1", text: "On it" });
    await until("the button goes away when the session goes on", async () => (await page.locator(id("notice-sign-in")).count()) === 0);
    check("the focus is in the composer", await page.evaluate(() => document.activeElement?.matches('[data-testid="composer"]') === true));
    await sleep(2_300);
    const kept = (await saved(page)) + logs.join("\n");
    check("the session is saved, and nothing of the sign-in", kept.includes("Fix the tests") && !/secret-|person@example|ABCD-1234|xn--exmple/.test(kept));
  } finally {
    await app?.close().catch(() => {});
    await server.stop();
  }
}

async function server(): Promise<void> {
  const daemon = built("ade-daemon");
  const pretend = built("examples/fake_agent");
  const work = join(folder, "demo-project");
  mkdirSync(work);
  const agents = join(folder, "agents.json");
  const many = join(folder, "signed-in-many");
  const one = join(folder, "signed-in-one");
  writeFileSync(agents, JSON.stringify({
    many: { name: "Pretend agent", command: pretend, args: [`--signed-in=${many}`, "--methods=browser,link,bad-link,wait,fail,terminal,proxy,hidden,unknown", "--status", "--logout"], askMode: "ask" },
    one: { name: "Small agent", command: pretend, args: [`--signed-in=${one}`, "--methods=terminal"], askMode: "ask" },
  }));
  let app: ElectronApplication | undefined;
  let output = "";
  try {
    let page: Page;
    ({ app, page } = await launch({ ADE_DAEMON: daemon, ADE_DATA: join(folder, "data"), ADE_AGENTS: agents, ADE_USER_DATA: join(folder, "user-2") }));
    app.process().stderr!.on("data", (data) => (output += data));
    app.process().stdout!.on("data", (data) => (output += data));
    page.on("console", (m) => (output += m.text()));
    await noBrowser(app);
    const begin = async (name: string) => {
      await method(page, name).check();
      await page.click(id("sign-in-continue"));
    };
    const lastText = async () => (await page.locator(".row.text").last().textContent({ timeout: 200 }).catch(() => "")) ?? "";

    // From the notice, with a link
    await chooseAgent(page, "many");
    await typeFolder(page, work);
    await page.fill(id("new-session-text"), "hello there");
    await page.click(id("new-session-start"));
    await page.locator(id("notice-sign-in")).click();
    await reaches(page, "choose");
    const names = await page.locator(id("sign-in-method")).evaluateAll((all) => all.map((e) => (e as HTMLElement).dataset.methodId));
    check("the methods are the agent's own, without unknown types", names.length === 8 && !names.includes("unknown"), names);
    check("the agent says that it is signed out", (await text(page, "sign-in-status")) === "Signed out");
    await method(page, "proxy").check();
    check("a method with a refused variable can't run", (await page.locator(id("sign-in-continue")).isDisabled()) && (await text(page, "sign-in-command")).includes("https_proxy="));

    await begin("fail");
    await until("the agent's reason is shown", async () => ((await page.locator(id("sign-in-error")).textContent({ timeout: 200 }).catch(() => "")) ?? "").includes("The pretend login failed"));
    check("the agent is signed out, and the message waits", (await title(page)) === "Pretend agent isn't signed in" && (await text(page, "sign-in")).includes("Your message is kept"), await text(page, "sign-in"));
    await shot(page, "failed");
    await page.click(id("sign-in-other"));
    await begin("wait");
    await reaches(page, "working");
    await shot(page, "browser");
    await page.click(id("sign-in-other"));
    await method(page, "bad-link").waitFor();
    await begin("bad-link");
    await until("a link without https is declined", async () => (await step(page)) === "choose" && (await page.locator(id("sign-in-error")).count()) === 1);
    await page.click(id("sign-in-other"));
    await begin("link");
    await page.locator(id("link-refuse")).click();
    await until("refusing the link ends the method", async () => (await step(page)) === "choose");
    await page.click(id("sign-in-other"));
    await begin("link");
    await page.locator(id("link-open")).waitFor();
    check("the link and its message are shown in full", (await text(page, "link-address")) === "https://example.com/device?from=ade" && (await text(page, "link-message")) === "Enter the code ABCD-1234");
    await sleep(600);
    await shot(page, "link");
    await page.click(id("link-open"));
    await reaches(page, null);
    await until("the waiting message is answered", async () => (await lastText()).includes("Olá, 日本 👋"));
    check("the message is there once", (await page.locator(".row.user").count()) === 1);
    check("the browser was asked once", JSON.stringify(await opened(app)) === '["https://example.com/device?from=ade"]', await opened(app));

    // From the form, in a terminal
    await page.click(id("new-session"));
    await chooseAgent(page, "one");
    await signInFromForm(page);
    await reaches(page, "choose");
    check("without a status, none is claimed", (await page.locator(id("sign-in-status")).count()) === 0);
    await page.click(id("sign-in-continue"));
    await reaches(page, "working");
    await sleep(500);
    await shot(page, "terminal");
    await page.keyboard.type("tell-nobody-4711\n");
    await page.locator(id("sign-in-again")).waitFor();
    check("after a failure, the terminal stays to read why", (await page.locator(id("sign-in-terminal")).count()) === 1 && (await page.locator(id("sign-in-error")).count()) === 1);
    await shot(page, "terminal-failed");
    await page.click(id("sign-in-again"));
    await reaches(page, "working");
    await sleep(300);
    await page.keyboard.type("good\n");
    await reaches(page, null);
    check("the form says that it worked", (await text(page, "signed-in")) === "Signed in");
    await page.fill(id("new-session-text"), "hello again");
    await page.click(id("new-session-start"));
    await until("the agent works now", async () => (await lastText()).includes("Olá, 日本 👋"));

    // Accounts, and signing out
    await page.click(id("new-session"));
    await chooseAgent(page, "many");
    await signInFromForm(page);
    await reaches(page, "choose");
    check("the account is shown", (await page.locator(id("sign-in")).textContent())!.includes("person@example.com"));
    await page.click(id("sign-out"));
    await until("signing out works", async () => (await text(page, "sign-in-status")) === "Signed out");
    await begin("wait");
    await reaches(page, "working");

    await sleep(2_300);
    output += await saved(page);
    await app.close();
    app = undefined;
    // Everything that the app and the server wrote, in the two ways that text is stored.
    for (const name of readdirSync(folder, { recursive: true, withFileTypes: true })) {
      if (!name.isFile() || name.name === "agents.json") continue;
      const data = readFileSync(join(name.parentPath, name.name));
      output += data.toString("latin1") + data.toString("utf16le");
    }
    const secrets = ["tell-nobody", "Wrong code", "person@example.com", "device?from=ade", "ABCD-1234"].filter((secret) => output.includes(secret));
    check("nothing of the sign-ins is in the logs or on the disk", secrets.length === 0 && output.includes("hello again"), secrets);
    await sleep(500);
    let left = "";
    try { left = execFileSync("pgrep", ["-f", folder], { encoding: "utf8" }); } catch { /* None. */ }
    check("no process stays behind", left === "", left);
  } finally {
    await app?.close().catch(() => {});
  }
}

for (const [name, part] of Object.entries({ page, server })) {
  if (only && only !== name) continue;
  await part().catch((error: unknown) => check(`the part "${name}" finished`, false, String(error)));
}
rmSync(folder, { recursive: true, force: true });
finish();
