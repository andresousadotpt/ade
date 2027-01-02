// The browser beside the chat: pages of this computer and of another server, and pages that try to get out. docs/beside-the-chat.md.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/browser.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { rmSync } from "node:fs";
import { createServer, request, type IncomingMessage, type ServerResponse } from "node:http";
import { connect } from "node:net";
import { networkInterfaces } from "node:os";
import { join } from "node:path";
import type { ElectronApplication } from "playwright-core";
import { isThisComputer, nearSide, PageProxy } from "../src/page-proxy.ts";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
type Port = { port: number; close: () => void };
const listen = (answer: (ask: IncomingMessage, answer: ServerResponse) => void, host = "127.0.0.1") => new Promise<Port>((done) => {
  const server = createServer(answer);
  server.on("upgrade", (ask, socket) => {
    const key = ask.headers["sec-websocket-key"] as string;
    void import("node:crypto").then(({ createHash }) => {
      socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${createHash("sha1").update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest("base64")}\r\n\r\n`);
      socket.write(Buffer.from([0x81, 5, ...Buffer.from("hello")]));
    });
  });
  server.listen(0, host, () => done({ port: (server.address() as { port: number }).port, close: () => { server.close(); server.closeAllConnections(); } }));
});

/** What the page of a program said, and what it was asked. */
const asked: { url: string; headers: IncomingMessage["headers"] }[] = [];
const html = (title: string, body: string) => `<!doctype html><meta charset="utf-8"><title>${title}</title><body style="font:16px sans-serif;margin:24px">${body}`;
const pages: Record<string, (ask: IncomingMessage, answer: ServerResponse) => void> = {
  "/": (_, answer) => answer.end(html("Orders", `<h1>Monthly orders</h1><p>50,000 orders, June to December</p><a id="next" href="/orders?month=7">July</a> <a id="web" href="https://example.com/orders">The web</a> <a id="blank" href="/orders" target="_blank">New window</a> <a id="blank-web" href="https://example.com/new" target="_blank">New window on the web</a> <a id="jump" href="/jump">Jump</a> <a id="file" href="/report.zip">Report</a><input id="name">`)),
  "/orders": (_, answer) => answer.end(html("July", "<h1>July</h1>")),
  "/jump": (_, answer) => void answer.writeHead(302, { Location: "https://example.com/jump" }).end(),
  "/report.zip": (_, answer) => void answer.writeHead(200, { "Content-Type": "application/zip", "Content-Disposition": "attachment" }).end("zip"),
  "/said": (ask, answer) => {
    let text = "";
    ask.on("data", (part) => (text += part));
    ask.on("end", () => answer.end(`you said ${text}`));
  },
  // Takes the cursor as often as it can.
  "/grabs": (_, answer) => answer.end(html("Grabs", "<input autofocus id=name><script>setInterval(() => { window.focus(); document.querySelector('input').focus(); }, 20)</script>")),
  "/holds": (_, answer) => answer.end(html("Holds", "<script>addEventListener('beforeunload', (e) => { e.preventDefault(); e.returnValue = 'stay'; })</script><button id=b>x</button>")),
};
const program = (ask: IncomingMessage, answer: ServerResponse) => {
  asked.push({ url: ask.url!, headers: ask.headers });
  const page = pages[new URL(ask.url!, "http://x").pathname];
  if (!page) return void answer.writeHead(404).end();
  if (!answer.headersSent && ask.url !== "/report.zip" && ask.url !== "/jump") answer.setHeader("Content-Type", "text/html");
  page(ask, answer);
};

const hetzner = new Other("hetzner-1");
let app: ElectronApplication | undefined;
const open: { close: () => void }[] = [];
try {
  const site = await listen(program);
  open.push(site);

  // The proxy alone
  const went: number[] = [];
  const proxy = new PageProxy(async (port) => {
    went.push(port);
    return new Promise((done, failed) => {
      const socket = connect(port, "127.0.0.1", () => done(socket));
      socket.once("error", failed);
    });
  });
  open.push(proxy);
  const door = await proxy.port;
  const pass = `Basic ${Buffer.from(`${proxy.user}:${proxy.password}`).toString("base64")}`;
  const through = (url: string, more: object = {}) => new Promise<{ status: number; text: string }>((done) => {
    const ask = request({ host: "127.0.0.1", port: door, path: url, agent: false, headers: { Host: new URL(url).host, "Proxy-Authorization": pass, ...more } }, (answer) => {
      let text = "";
      answer.on("data", (part) => (text += part));
      answer.on("end", () => done({ status: answer.statusCode!, text }));
    });
    ask.on("error", () => done({ status: 0, text: "" }));
    ask.end();
  });
  const here = `http://localhost:${site.port}`;
  check("the proxy carries a request", (await through(`${here}/orders`)).text.includes("July"));
  check("and keeps its password for itself", asked.at(-1)?.headers["proxy-authorization"] === undefined, asked.at(-1)?.headers);
  for (const wrong of ["", "Basic eA==", pass.slice(0, -4), pass.toUpperCase()]) check(`it needs its password, not "${wrong.slice(0, 8)}"`, (await through(`${here}/orders`, { "Proxy-Authorization": wrong })).status === 407);
  const own = Object.values(networkInterfaces()).flat().flatMap((one) => (one && one.family === "IPv4" && !one.internal ? [one.address] : []));
  const before = went.length;
  for (const address of own.slice(0, 2)) check("an address of this computer is not the web", (await isThisComputer(address)) && (await through(`http://${address}:${site.port}/orders`)).status === 0);
  // `networkInterfaces` leaves out some, such as a network for containers that rests.
  for (const address of [...own.slice(0, 2), "127.0.0.1", "::1"]) check("the system itself says which addresses are its own", (await nearSide(address)) === address, [address, await nearSide(address)]);
  for (const address of ["192.0.2.1", "2001:db8::1", "::ffff:192.0.2.1"]) check(`${address} is another computer`, !(await isThisComputer(address)) && (await nearSide(address)) !== address);
  check("also not written in another way", (await Promise.all(["[::ffff:127.0.0.1]", "[::ffff:7f00:1]"].map((host) => through(`http://${host}:${site.port}/orders`)))).every(({ status }) => status === 0));
  check("none of them went to the server either", went.length === before, went);
  for (const host of ["127.0.0.1", "127.1", "0x7f.0.0.1", "app.localhost", "localhost."]) check(`${host} is the server of the session`, (await through(`http://${host}:${site.port}/orders`)).text.includes("July"));

  // A page at home
  await hetzner.start();
  const { app: started, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") });
  app = started;
  const view = <T>(script: string) => started.evaluate(({ webContents }, script) => webContents.getAllWebContents().find((one) => one.getType() === "webview")?.executeJavaScript(script, true), script) as Promise<T>;
  const title = () => view<string>("document.title").catch(() => "");
  const field = page.locator(id("page-address"));
  const go = async (address: string) => {
    await field.fill(address);
    await field.press("Enter");
  };
  await home(page, "POST", "/sessions", { agent: "pretend", folder: project("work/acme-api"), text: `write README.md` });
  await page.locator(".session").first().click();
  await page.click(id("open-browser"));
  await page.locator(id("page-places")).waitFor();
  await until("it lists the program", async () => (await page.locator(id("page-port")).allTextContents()).some((text) => text.startsWith(`localhost:${site.port}`)));
  check("and not ADE itself", await page.evaluate(async () => !document.querySelector('[data-testid="page-places"]')!.textContent!.includes(new URL((await window.ade!.connection()).url).port)));
  check("the field has the cursor", await field.evaluate((field) => document.activeElement === field));
  await shot(page, "1-places");
  await page.locator(id("page-port"), { hasText: `localhost:${site.port}` }).click();
  await until("a click opens it", async () => (await title()) === "Orders");
  check("the field says where it is", (await field.inputValue()) === `localhost:${site.port}`, await field.inputValue());

  // In the page
  await view("document.querySelector('#next').click()");
  await until("the field follows a link", async () => (await field.inputValue()) === `localhost:${site.port}/orders?month=7`);
  await shot(page, "2-page");
  await go(String(site.port));
  await until("a port is enough", async () => (await title()) === "Orders");
  const rights = await view<Record<string, unknown>>(`(async () => {
    const state = (name) => navigator.permissions.query({ name }).then(({ state }) => state, (error) => error.name);
    // Some of these never answer when nobody may have them.
    const fails = (ask) => Promise.race([Promise.resolve().then(ask).then(() => "worked", (error) => error.name), new Promise((done) => setTimeout(done, 2000, "no answer"))]);
    return {
      ade: typeof window.ade, require: typeof require, process: typeof process, module: typeof module, opener: String(window.opener), top: window.top === window,
      agent: navigator.userAgent, asks: [alert("x"), confirm("x")],
      camera: await fails(() => navigator.mediaDevices.getUserMedia({ video: true })), screen: await fails(() => navigator.mediaDevices.getDisplayMedia()),
      clipboard: await fails(() => navigator.clipboard.writeText("x")), reads: await fails(() => navigator.clipboard.readText()),
      place: await new Promise((done) => navigator.geolocation.getCurrentPosition(() => done("worked"), () => done("no"))), notices: await Notification.requestPermission(),
      usb: await fails(() => navigator.usb.requestDevice({ filters: [] })), full: await fails(() => document.body.requestFullscreen()), isFull: document.fullscreenElement !== null,
      states: await Promise.all(["camera", "geolocation", "notifications", "clipboard-read", "clipboard-write"].map(state)),
    };
  })()`);
  check("nothing of ADE or Node is in the page", [rights.ade, rights.require, rights.process, rights.module].join() === "undefined,undefined,undefined,undefined" && rights.opener === "null" && rights.top === true, rights);
  check("it has no rights", [rights.camera, rights.screen, rights.clipboard, rights.reads, rights.place, rights.usb, rights.full].every((said) => said !== "worked") && !rights.isFull && rights.notices === "denied" && (rights.states as string[]).every((state) => state === "denied"), rights);
  check("its questions don't hold anyone", JSON.stringify(rights.asks) === "[null,false]", rights.asks);
  check("it sees an ordinary browser", /^Mozilla\/5\.0 \([^)]+\) AppleWebKit\/[\d.]+ \(KHTML, like Gecko\) Chrome\/[\d.]+ Safari\/[\d.]+$/.test(String(rights.agent)), rights.agent);
  const processes = await app.evaluate(({ webContents }) => webContents.getAllWebContents().map((one) => ({ type: one.getType(), pid: one.getOSProcessId(), wishes: (one as any).getLastWebPreferences?.() })));
  check("it has a process of its own", processes.length === 2 && processes[0]!.pid !== processes[1]!.pid, processes.map(({ type, pid }) => [type, pid]));
  const made = processes.find(({ type }) => type === "webview")!.wishes;
  check("in a sandbox, without a script of the app", made.sandbox === true && made.nodeIntegration === false && made.contextIsolation === true && made.webSecurity === true && !made.preload, made);

  // Ways out
  const stays = async (name: string, script: string, address?: string) => {
    await view(script);
    if (address !== undefined) await until(`${name}: the address is shown`, async () => (await page.locator(`${id("page-leaves")} code`).textContent({ timeout: 2_000 }).catch(() => "")) === address);
    check(`${name}: the page stays`, (await title()) === "Orders" && (await field.inputValue()) === `localhost:${site.port}`, [await title(), await field.inputValue()]);
    if (address !== undefined) {
      await until(`${name}: the message goes away`, async () => {
        await page.locator(id("page-stay")).click({ timeout: 1_000 }).catch(() => {});
        return (await page.locator(id("page-leaves")).count()) === 0;
      });
    }
  };
  const click = (name: string) => `document.querySelector('#${name}').click()`;
  await view(click("web"));
  await page.locator(id("page-leaves")).waitFor();
  const inside = page.locator(`${id("page-leaves")} button`);
  await inside.first().dispatchEvent("click");
  check("a click that comes too early counts for nothing", (await page.locator(id("page-leaves")).count()) === 1 && (await inside.first().textContent()) === "Open in your browser");
  await shot(page, "3-leaves");
  await stays("a link to the web", click("web"), "https://example.com/orders");
  await stays("a new window on the web", click("blank-web"), "https://example.com/new");
  await stays("a script", "location.href = 'https://example.com/script'; 0", "https://example.com/script");
  await stays("a redirect", click("jump"), "https://example.com/jump");
  for (const address of ["file:///etc/hosts", "app://ade/", "data:text/html,x", "javascript:document.title='x'", "mailto:a@example.com", "chrome://gpu"]) await stays(address, `try { location.href = ${JSON.stringify(address.replace("document.title='x'", "void 0"))} } catch {} 0`);
  const windows = async () => await app!.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length);
  await stays("a window", "window.open('https://example.com/window'); 0", "https://example.com/window");
  await view(click("file"));
  check("no window was opened", (await windows()) === 1);
  await view(click("blank"));
  await until("a new window of the same program is this page", async () => (await title()) === "July");
  check("and still no window", (await windows()) === 1);

  // The page of ADE can't make just any page either.
  const made2 = await page.evaluate(async (port) => {
    const part = await window.ade!.pagePart("made-up");
    const tries: Record<string, string>[] = [{ partition: "other", src: `http://localhost:${port}/` }, { src: `http://localhost:${port}/` }, { partition: part, src: "https://example.com/" }, { partition: part, src: "file:///etc/hosts" }, { partition: part, src: "app://ade/" }];
    const before = document.querySelectorAll("webview").length;
    for (const one of tries) {
      const view = document.createElement("webview");
      for (const [name, value] of Object.entries(one)) view.setAttribute(name, value);
      view.setAttribute("preload", "file:///tmp/x.js");
      view.setAttribute("webpreferences", "nodeIntegration=yes,sandbox=no");
      document.body.append(view);
    }
    return before;
  }, site.port);
  await page.evaluate(() => new Promise((done) => setTimeout(done, 500)));
  check("only what the app gave out becomes a page", made2 === 1 && (await app.evaluate(({ webContents }) => webContents.getAllWebContents().filter((one) => one.getType() === "webview" && one.getURL() !== "").length)) === 1);
  await page.evaluate(() => { for (const view of document.querySelectorAll("body > webview")) view.remove(); });

  // The cursor stays where the user put it.
  await go(`${site.port}/grabs`);
  await until("the next page is there", async () => (await title()) === "Grabs");
  await page.click(id("composer"));
  await page.keyboard.type("this is for the agent", { delay: 15 });
  check("a page can't take the cursor", (await page.inputValue(id("composer"))) === "this is for the agent" && (await view("document.querySelector('input').value")) === "", [await page.inputValue(id("composer")), await view("document.querySelector('input').value")]);
  await page.fill(id("composer"), "");
  await go(`${site.port}/holds`);
  await until("the page that holds is there", async () => (await title()) === "Holds");
  await view("document.querySelector('button').click()");
  await page.click(id("page-again"));
  await until("loading again works", async () => (await title()) === "Holds" && (await page.locator(`${id("page-again")} .i`).count()) === 1);
  await view("location.href = '/orders'; 0");
  await until("it can't hold the user", async () => (await title()) === "July");

  // The field
  await go("example.com/x");
  await until("an address of the web is shown and not opened", async () => (await page.locator(`${id("page-leaves")} code`).textContent()) === "https://example.com/x");
  await page.locator(id("open-browser")).focus();
  check("and the field says again where the page is", (await field.inputValue()) === `localhost:${site.port}/orders`, await field.inputValue());
  await go("orders");
  await page.locator(id("page-wrong")).waitFor();
  await field.press("Escape");
  check("Escape gives the address back", (await field.inputValue()) === `localhost:${site.port}/orders` && (await page.locator(id("page-wrong")).count()) === 0);
  const gone = await listen(program);
  gone.close();
  await go(`${gone.port}`);
  await page.locator(id("page-gone")).waitFor();
  check("a program that isn't there", (await page.locator(id("page-gone")).textContent())!.startsWith(`localhost:${gone.port} did not answer`), await page.locator(id("page-gone")).textContent());
  await shot(page, "4-gone");

  // It goes when the tool closes, and comes back where it was.
  await go(`${site.port}/orders`);
  await until("July again", async () => (await title()) === "July");
  await view("localStorage.setItem('cart', '5'); document.cookie = 'who=me'; 0");
  await page.click(id("open-browser"));
  await until("the page is thrown away", async () => (await app!.evaluate(({ webContents }) => webContents.getAllWebContents().length)) === 1);
  await page.locator(".chat h1").click();
  await page.keyboard.press("Alt+KeyB");
  await until("the key brings it back", async () => (await title()) === "July");
  check("with what it stored", (await view("localStorage.getItem('cart') + document.cookie")) === "5who=me");

  // A link in the chat
  await page.click(id("open-browser"));
  await page.fill(id("composer"), `Look at [the report](http://localhost:${site.port}/) and [the web](https://example.com/)`);
  await page.press(id("composer"), "Enter");
  const link = page.locator(id("page-link"));
  // While the answer still comes, the start of the address is a link of its own.
  await link.getByText("the report", { exact: true }).waitFor();
  check("only a link to a program can be clicked", (await link.allTextContents()).join() === "the report", await link.allTextContents());
  await shot(page, "6-link");
  await link.first().click();
  await until("it opens beside the chat", async () => (await title()) === "Orders");

  // Another session has its own
  await home(page, "POST", "/sessions", { agent: "pretend", folder: project("work/storefront"), text: "hello" });
  await page.locator(".session", { hasText: "hello" }).click();
  await page.click(id("open-browser"));
  await page.locator(id("page-places")).waitFor();
  await go(`${site.port}/orders`);
  await until("the other session has its page", async () => (await title()) === "July");
  check("and nothing of the first one", (await view("localStorage.getItem('cart') + document.cookie")) === "null");

  // Another server
  const { invitation } = await hetzner.ask<{ invitation: string }>("POST", "/shared/invite", {});
  await home(page, "POST", "/shared/join", { invitation, name: "This Mac" });
  const { me } = await home<{ me: string }>(page, "GET", "/shared");
  await hetzner.ask("POST", "/shared/control", { machine: me, allowed: true });
  await hetzner.ask("POST", "/sessions", { agent: "pretend", folder: project("far/acme-api"), text: "far away" });
  await page.locator(".session", { hasText: "far away" }).click({ timeout: 40_000 });
  await page.locator('.chat h1:text-is("far away")').waitFor();
  await page.click(id("open-browser"));
  await until("the programs of that server are listed", async () => (await page.locator(id("page-port")).allTextContents()).some((text) => text.startsWith(`localhost:${site.port}`)), 20_000);
  await go(`${site.port}`);
  await until("a page of another server", async () => (await title()) === "Orders");
  check("it can't be opened in the user's browser", (await page.locator(id("page-outside")).count()) === 0);
  await shot(page, "5-far");
  check("it can send", (await view(`fetch("/said", { method: "POST", body: "x".repeat(100000) }).then((answer) => answer.text()).then((text) => text.length)`)) === 100_009);
  check("and use a WebSocket", (await view(`new Promise((done) => { const socket = new WebSocket("ws://" + location.host + "/live"); socket.onmessage = ({ data }) => done(data); socket.onerror = () => done("no"); })`)) === "hello");
  check("the password of the way stays out of it", !asked.some(({ headers }) => headers["proxy-authorization"] !== undefined || /Basic/.test(headers.authorization ?? "")));
  const owner = await app.evaluate(({ webContents }) => webContents.getAllWebContents().find((one) => one.getType() === "webview")!.session.resolveProxy("http://localhost:1/"));
  check("everything goes through the way", /^PROXY 127\.0\.0\.1:\d+$/.test(owner), owner);
  const seen = asked.length;
  check("a page there can't reach this computer", (await view(`fetch("http://[::ffff:127.0.0.1]:${site.port}/orders", { mode: "no-cors" }).then(() => "worked", () => "no")`)) === "no" && asked.length === seen);
  // Both are on this computer in the test, so only a server that is gone tells which way the page took.
  await hetzner.stop();
  await view("location.reload(); 0");
  await page.locator(id("page-gone")).waitFor({ timeout: 30_000 });
  await until("without that server there is no page", async () => (await page.locator(id("page-gone")).textContent())!.startsWith("hetzner-1 can't be reached now"), 30_000);
  await hetzner.start();
  await until("and it comes back with it", async () => {
    await page.locator(`${id("page-gone")} button`).click({ timeout: 1_000 }).catch(() => {});
    return (await title()) === "Orders";
  }, 40_000);
} catch (error) {
  check("no error", false, error instanceof Error ? error.stack : String(error));
} finally {
  await app?.close();
  await hetzner.stop();
  for (const one of open) one.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
