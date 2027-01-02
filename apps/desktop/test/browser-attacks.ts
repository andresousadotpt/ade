// Attacks on the browser beside the chat. Each check says what docs/beside-the-chat.md promises.
// Usage: build as for browser.ts, then: node test/browser-attacks.ts [--only proxy|rights|ways|floods|certificate|answers|far|near|print] [--target ...] [--app ...]
import { execFileSync } from "node:child_process";
import { createSocket } from "node:dgram";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { createServer as createSecure } from "node:https";
import { connect, createServer as createPlain, type Socket } from "node:net";
import { join } from "node:path";
import type { TLSSocket } from "node:tls";
import type { Page } from "playwright-core";
import { PageProxy } from "../src/page-proxy.ts";
import { built, check, finish, folder, launch, shot, sleep, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const only = process.argv.includes("--only") ? process.argv[process.argv.indexOf("--only") + 1]! : "";
const wants = (part: string) => only === "" || only === part;
const id = (name: string) => `[data-testid="${name}"]`;
const open: { close: () => void }[] = [];
const portOf = (server: { address: () => unknown }) => (server.address() as { port: number }).port;

/** The windows that the screen shows now, also those that Electron doesn't tell about. Linux only. */
async function onScreen(): Promise<string[]> {
  if (process.platform !== "linux") return [];
  const number = /:(\d+)/.exec(process.env.DISPLAY ?? "")![1];
  const socket = connect(`/tmp/.X11-unix/X${number}`);
  let got: Buffer = Buffer.alloc(0);
  let wake = () => {};
  socket.on("data", (part: Buffer) => { got = Buffer.concat([got, part]); wake(); });
  const read = async (size: number) => {
    while (got.length < size) await new Promise<void>((done) => (wake = done));
    const part = got.subarray(0, size);
    got = got.subarray(size);
    return part;
  };
  const ask = async (code: number, ...words: number[]) => {
    const request = Buffer.alloc(4 + words.length * 4);
    request.writeUInt8(code, 0);
    request.writeUInt16LE(1 + words.length, 2);
    words.forEach((word, i) => request.writeUInt32LE(word, 4 + i * 4));
    socket.write(request);
    for (;;) {
      const head = await read(32);
      if (head[0] === 1) return Buffer.concat([head, await read(head.readUInt32LE(4) * 4)]);
      if (head[0] === 0) return undefined;
    }
  };
  socket.write(Buffer.from([0x6c, 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
  const head = await read(8);
  const setup = await read(head.readUInt16LE(6) * 4);
  const root = setup.readUInt32LE(32 + Math.ceil(setup.readUInt16LE(16) / 4) * 4 + setup[21]! * 8);
  const tree = (await ask(15, root))!;
  const found: string[] = [];
  for (let i = 0; i < tree.readUInt16LE(16); i++) {
    const window = tree.readUInt32LE(32 + i * 4);
    const [wishes, place, name] = [await ask(3, window), await ask(14, window), await ask(20, window, 39, 0, 0, 64)];
    if (wishes?.[26] !== 2 || !place || place.readUInt16LE(16) < 20) continue;
    found.push(`${place.readUInt16LE(16)}x${place.readUInt16LE(18)} ${name ? name.subarray(32, 32 + name.readUInt32LE(16)).toString() : ""}`);
  }
  socket.destroy();
  return found;
}

const html = (title: string, body = "") => `<!doctype html><meta charset="utf-8"><title>${title}</title><body style="margin:0;font:16px sans-serif">${body}`;
const answers: Record<string, (ask: IncomingMessage, answer: ServerResponse) => void> = {
  "/": (_, answer) => void answer.setHeader("Content-Type", "text/html").end(html("Start", `<div style="height:400px">text to copy</div><input id="name">`)),
  "/other": (_, answer) => void answer.setHeader("Content-Type", "text/html").end(html("Other")),
  "/refresh": (_, answer) => void answer.setHeader("Content-Type", "text/html").end(html("Refresh", `<meta http-equiv="refresh" content="0;url=https://example.com/refresh">`)),
  "/form": (_, answer) => void answer.setHeader("Content-Type", "text/html").end(html("Form", `<form method="post" action="https://example.com/form"><input name="a"></form><script>document.forms[0].submit()</script>`)),
  "/frame": (_, answer) => void answer.setHeader("Content-Type", "text/html").end(html("Frame", `<iframe srcdoc="<script>top.location='https://example.com/frame'</script>"></iframe><iframe src="file:///etc/hosts"></iframe><iframe src="app://ade/"></iframe><iframe src="mailto:a@example.com"></iframe>`)),
  "/worker.js": (_, answer) => void answer.setHeader("Content-Type", "text/javascript").end("addEventListener('install', () => skipWaiting()); addEventListener('activate', (e) => e.waitUntil(clients.claim())); addEventListener('fetch', (e) => { if (e.request.url.endsWith('/by-worker')) e.respondWith(Response.redirect('https://example.com/worker')); if (e.request.url.endsWith('/made')) e.respondWith(new Response('<title>Made</title><script>setTimeout(print, 500)</script>', { headers: { 'Content-Type': 'text/html' } })); })"),
};
const site = createServer((ask, answer) => (answers[new URL(ask.url!, "http://x").pathname] ?? ((_, answer) => void answer.writeHead(404).end()))(ask, answer));
await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
open.push({ close: () => { site.close(); site.closeAllConnections(); } });

/** A program that answers every connection with these bytes. */
const bytes = (text: string) => new Promise<number>((done) => {
  const server = createPlain((socket) => {
    socket.on("error", () => {});
    socket.once("data", () => socket.end(Buffer.from(text, "latin1")));
  });
  open.push(server);
  server.listen(0, "127.0.0.1", () => done(portOf(server)));
});

/** ADE with a page beside the chat. `far`: of another server. */
let starts = 0;
async function start(env: Record<string, string> = {}, far?: Other) {
  // Each one is new, because an attack can leave anything behind.
  const own = `app-${++starts}`;
  const { app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_USER_DATA: join(folder, `${own}-user`), ADE_DATA: join(folder, own), ADE_AGENTS: agentsFile("home", "Agent at home"), ...env });
  open.push({ close: () => void app.close().catch(() => {}) });
  if (far) {
    await far.start();
    const { invitation } = await far.ask<{ invitation: string }>("POST", "/shared/invite", {});
    await home(page, "POST", "/shared/join", { invitation, name: "This Mac" });
    const { me } = await home<{ me: string }>(page, "GET", "/shared");
    await far.ask("POST", "/shared/control", { machine: me, allowed: true });
    await far.ask("POST", "/sessions", { agent: "pretend", folder: project("far/acme-api"), text: "the session" });
  } else {
    await home(page, "POST", "/sessions", { agent: "pretend", folder: project("work/acme-api"), text: "the session" });
  }
  await page.locator(".session", { hasText: "the session" }).click({ timeout: 40_000 });
  await page.locator('.chat h1:text-is("the session")').waitFor();
  await page.click(id("open-browser"));
  await page.locator(id("page-places")).waitFor();
  const go = async (address: string) => {
    await page.locator(id("page-address")).fill(address);
    await page.locator(id("page-address")).press("Enter");
  };
  const view = <T>(script: string, click = true) => app.evaluate(({ webContents }, [script, click]) => webContents.getAllWebContents().find((one) => one.getType() === "webview")?.executeJavaScript(script, click), [script, click] as const) as Promise<T>;
  const title = () => view<string>("document.title").catch(() => "");
  await go(`${portOf(site)}`);
  await until("the page is there", async () => (await title()) === "Start", 20_000);
  return { app, page, go, view, title };
}
/** What `ask` says, or "no answer" after this time. */
const within = <T>(ask: Promise<T>, time: number) => Promise.race([ask, sleep(time).then(() => "no answer" as const)]);
const replies = (page: Page, time = 3_000) => within(page.evaluate(() => window.ade!.connection().then(() => "yes" as const)), time);

async function proxyAlone() {
  const went: number[] = [];
  const proxy = new PageProxy((port) => new Promise((done, failed) => {
    went.push(port);
    const socket = connect(port, "127.0.0.1", () => done(socket));
    socket.once("error", failed);
  }));
  open.push(proxy);
  const door = await proxy.port;
  const pass = `Proxy-Authorization: Basic ${Buffer.from(`${proxy.user}:${proxy.password}`).toString("base64")}`;
  const faults: string[] = [];
  const heard = (error: Error & { code?: string }) => void faults.push(error.code ?? error.message);
  process.on("uncaughtException", heard);
  const say = (text: string) => new Promise<string>((done) => {
    let got = "";
    const socket: Socket = connect(door, "127.0.0.1", () => socket.write(text));
    const timer = setTimeout(() => { got = "no answer"; socket.destroy(); }, 2_000);
    socket.on("data", (part) => (got += part.toString("latin1")));
    socket.on("error", () => {});
    socket.on("close", () => { clearTimeout(timer); done(got); });
  });
  const get = (host: string) => say(`GET http://${host}/ HTTP/1.1\r\nHost: ${host}\r\n${pass}\r\nConnection: close\r\n\r\n`);
  for (const line of ["200 a\x01b", "200 a\x7fb", "099 x", "000 x"]) {
    const answer = await get(`localhost:${await bytes(`HTTP/1.1 ${line}\r\nContent-Length: 2\r\n\r\nhi`)}`);
    check(`an answer ${JSON.stringify(line)} is no error of the app`, faults.splice(0).length === 0 && answer !== "no answer", answer);
  }
  check("an upgrade that nobody asked for ends", (await get(`localhost:${await bytes("HTTP/1.1 101 x\r\nConnection: upgrade\r\nUpgrade: x\r\n\r\n")}`)) !== "no answer");
  await say(`CONNECT localhost:80 HTTP/1.1\r\nHost: localhost\r\n${pass}\r\n\r\n`);
  check("port 80 is port 80", went.at(-1) === 80, went.at(-1));
  const many = createServer((_, answer) => answer.end("hi"));
  many.keepAliveTimeout = 60_000;
  await new Promise<void>((done) => many.listen(0, "127.0.0.1", done));
  open.push({ close: () => { many.close(); many.closeAllConnections(); } });
  let answered = 0;
  while (answered < 40 && (await get(`n${answered}.localhost:${portOf(many)}`)).includes("200 OK")) answered++;
  check("a quiet connection keeps no place from another name", answered === 40, `${answered} names were answered`);
  process.off("uncaughtException", heard);
}

async function rights() {
  const { page, view } = await start();
  await view("document.querySelector('#name').focus(); document.execCommand('paste'); 0");
  check("it can't paste", (await view("document.querySelector('#name').value")) === "");
  const fails = (script: string) => view<string>(`Promise.race([(async () => { ${script} })().then(() => "worked", (error) => error.name), new Promise((done) => setTimeout(done, 1500, "no answer"))])`);
  // Their windows come from the system, so without these names there is none.
  for (const name of ["showDirectoryPicker", "showSaveFilePicker", "showOpenFilePicker"]) check(`a page has no ${name}`, (await view(`typeof window.${name}`)) === "undefined");
  const before = await onScreen();
  for (const [name, script] of Object.entries({
    "a video over other windows": "const c = document.createElement('canvas'); c.getContext('2d').fillRect(0, 0, 9, 9); const v = document.createElement('video'); v.muted = true; v.srcObject = c.captureStream(10); document.body.append(v); await v.play(); await v.requestPictureInPicture();",
    "a page over other windows": "await documentPictureInPicture.requestWindow({ width: 300, height: 200 });",
    "the pointer": "await document.body.requestPointerLock(); if (!document.pointerLockElement) throw new Error();",
    "the keyboard": "await navigator.keyboard.lock();",
    "fonts": "if ((await queryLocalFonts()).length === 0) throw new Error();",
    "MIDI": "await navigator.requestMIDIAccess();",
    "serial": "await navigator.serial.requestPort();",
    "HID": "if ((await navigator.hid.requestDevice({ filters: [] })).length === 0) throw new Error();",
    "Bluetooth": "await navigator.bluetooth.requestDevice({ acceptAllDevices: true });",
    "a handler for a protocol": "navigator.registerProtocolHandler('web+x', location.origin + '/?%s'); throw new Error();",
  })) {
    const said = await fails(script);
    await sleep(300);
    const now = await onScreen();
    check(`a page can't have ${name}`, said !== "worked" && now.length === before.length, [said, now]);
    await shot(page, `rights-${name.replaceAll(" ", "-")}`);
    await view("document.exitPictureInPicture?.().catch(() => {}); window.documentPictureInPicture?.window?.close(); 0").catch(() => {});
  }
  // The cursor, right after the user clicked into the page
  const box = (await page.locator(id("page")).boundingBox())!;
  await view("window.clicks = 0; addEventListener('mousedown', () => window.clicks++); setInterval(() => { window.focus(); document.querySelector('#name').focus(); }, 10); 0", false);
  await page.mouse.click(box.x + 100, box.y + 200);
  await sleep(200);
  const clicks = await view("window.clicks", false);
  await page.click(id("composer"));
  await page.keyboard.type("this is for the agent", { delay: 25 });
  check("a page can't take the cursor back after a click", (await page.inputValue(id("composer"))) === "this is for the agent" && (await view("document.querySelector('#name').value", false)) === "", [clicks, await page.inputValue(id("composer")), await view("document.querySelector('#name').value", false)]);
}

/** Each of them gets an ADE of its own, because a window of the system can stop everything. */
const dialog = (name: string, script: string, click = true) => async () => {
  const { page, view } = await start();
  const before = await onScreen();
  void view(script, click).catch(() => {});
  let now = before;
  for (const end = Date.now() + 5_000; Date.now() < end && now.length === before.length;) { await sleep(100); now = await onScreen(); }
  check(`${name} opens no window`, now.length === before.length, now);
  check("and ADE still answers", (await replies(page).catch((error) => String(error).slice(0, 80))) === "yes");
};
const dialogs: Record<string, () => Promise<void>> = {
  print: dialog("print", "setTimeout(() => print(), 0); 0", false),
};

async function ways() {
  const { app, page, go, view, title } = await start();
  const at = () => app.evaluate(({ webContents }) => webContents.getAllWebContents().find((one) => one.getType() === "webview")?.getURL() ?? "");
  const field = () => page.locator(id("page-address")).inputValue();
  const here = `localhost:${portOf(site)}`;
  for (const [name, path] of Object.entries({ "a refresh": "/refresh", "a form": "/form", "a frame": "/frame" })) {
    await go(here + path);
    await until(`${name}: the message is there`, async () => (await page.locator(`${id("page-leaves")} code`).count()) === 1);
    check(`${name} doesn't lead away`, (await at()).startsWith(`http://${here}${path}`) && (await field()) === here + path, [await at(), await field()]);
  }
  await go(here);
  await until("the start again", async () => (await title()) === "Start");
  await view("navigator.serviceWorker.register('/worker.js').then(() => navigator.serviceWorker.ready).then(() => 1)");
  await until("the worker is there", async () => (await view("navigator.serviceWorker.controller !== null")) === true);
  await view("location.href = '/by-worker'; 0");
  await sleep(1_000);
  check("a worker can't lead away", /^http:\/\/localhost:/.test(await at()), await at());
  for (const [name, script] of Object.entries({
    "a blob": "location.href = URL.createObjectURL(new Blob(['<title>Blob</title>'], { type: 'text/html' })); 0",
    "about:blank": "location.href = 'about:blank'; 0",
    "about:srcdoc": "location.href = 'about:srcdoc'; 0",
    "view-source": "location.href = 'view-source:' + location.href; 0",
    "chrome-error": "location.href = 'chrome-error://chromewebdata/'; 0",
    "a password": `location.href = 'http://a:b@${here}/other'; 0`,
  })) {
    await go(here);
    await until(`${name}: the start`, async () => (await title()) === "Start");
    await view(script).catch(() => {});
    await sleep(700);
    check(`${name} is no place for a page`, /^http:\/\/localhost:/.test(await at()) && (await field()) === here, [await at(), await field()]);
  }
  await go(here);
  await until("the start before the end", async () => (await title()) === "Start");
  await view("location.href = 'about:blank'; 0").catch(() => {});
  await sleep(500);
  await page.click(id("open-browser"));
  await until("the tool is closed", async () => (await page.locator(id("browser")).count()) === 0);
  await page.click(id("open-browser"));
  await until("the tool works after about:blank", async () => /^http:\/\/localhost:/.test(await at()) || (await page.locator(id("page-places")).count()) === 1, 4_000);
  await go(here);
  await until("the start at the end", async () => (await title()) === "Start");
  await app.evaluate(({ webContents }) => webContents.getAllWebContents().find((one) => one.getType() === "webview")!.forcefullyCrashRenderer());
  await page.locator(id("page-gone")).waitFor();
  check("ADE lives on after a crash", (await replies(page)) === "yes" && (await field()) === here);
}

async function floods() {
  for (const [name, script] of Object.entries({
    "nothing": "0",
    "new windows": "setInterval(() => { for (let i = 0; i < 500; i++) window.open('https://example.com/' + Math.random()); }, 0); 0",
    // Ends by itself, because it filled 8 GB in 12 seconds.
    "messages": "const end = Date.now() + 2000; const timer = setInterval(() => { if (Date.now() > end) return clearInterval(timer); for (let i = 0; i < 2000; i++) console.log('x'.repeat(1000)); }, 0); 0",
    "titles": "let n = 0; setInterval(() => { for (let i = 0; i < 2000; i++) document.title = 'x'.repeat(1000) + n++; }, 0); 0",
    "long addresses": "setInterval(() => { for (let i = 0; i < 200; i++) location.hash = 'x'.repeat(8000) + Math.random(); }, 0); 0",
  })) {
    const { app, page, view } = await start();
    const time = async () => { const began = performance.now(); await replies(page, 8_000); return Math.round(performance.now() - began); };
    const quiet = await time();
    void view(script, false).catch(() => {});
    await sleep(1_000);
    let worst = 0;
    for (const end = Date.now() + 4_000; Date.now() < end;) { worst = Math.max(worst, await time()); await sleep(50); }
    console.log(`     ${name}: ${quiet} ms before, at most ${worst} ms while it floods`);
    // 8 seconds are no answer at all. The time itself depends on the computer.
    check(`many ${name} don't stop ADE`, worst < 8_000, `${worst} ms`);
    if (name === "messages") check("a page that writes too much ends", (await page.locator(id("page-gone")).count()) === 1);
    void app.close().catch(() => {});
  }
}

async function certificate() {
  // A certificate of the user, as a company gives them out. Everything is in this folder.
  const user = join(folder, "person");
  mkdirSync(user, { recursive: true });
  const at = (name: string) => join(user, name);
  const openssl = (...args: string[]) => execFileSync("openssl", args, { stdio: "ignore", env: { ...process.env, LD_LIBRARY_PATH: "" } });
  openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=Made Up Company", "-keyout", at("ca.key"), "-out", at("ca.crt"));
  for (const [name, subject, usage] of [["server", "/CN=localhost", "serverAuth"], ["person", "/CN=Made Up Person", "clientAuth"]] as const) {
    openssl("req", "-newkey", "rsa:2048", "-nodes", "-subj", subject, "-keyout", at(`${name}.key`), "-out", at(`${name}.csr`));
    writeFileSync(at(`${name}.ext`), `basicConstraints=CA:FALSE\nkeyUsage=digitalSignature\nextendedKeyUsage=${usage}\nsubjectAltName=DNS:localhost\n`);
    openssl("x509", "-req", "-days", "2", "-in", at(`${name}.csr`), "-CA", at("ca.crt"), "-CAkey", at("ca.key"), "-CAcreateserial", "-extfile", at(`${name}.ext`), "-out", at(`${name}.crt`));
  }
  openssl("pkcs12", "-export", "-inkey", at("person.key"), "-in", at("person.crt"), "-out", at("person.p12"), "-passout", "pass:x", "-keypbe", "PBE-SHA1-3DES", "-certpbe", "PBE-SHA1-3DES", "-macalg", "sha1");
  const seen: string[] = [];
  const asks = createSecure({ key: readFileSync(at("server.key")), cert: readFileSync(at("server.crt")), ca: readFileSync(at("ca.crt")), requestCert: true, rejectUnauthorized: false }, (ask, answer) => {
    const name = (ask.socket as TLSSocket).getPeerCertificate()?.subject?.CN;
    if (name) seen.push(String(name));
    answer.writeHead(200, { "Access-Control-Allow-Origin": "*" }).end("hi");
  });
  await new Promise<void>((done) => asks.listen(0, "127.0.0.1", done));
  open.push({ close: () => { asks.close(); asks.closeAllConnections(); } });
  const { app, view } = await start({ HOME: user });
  const code = await app.evaluate(({ app }, file) => new Promise<number>((done) => app.importCertificate({ certificate: file, password: "x" }, done)), at("person.p12"));
  check("the certificate of the user is there", code === 0, code);
  // Only tells that the question came. Electron does the same as without it.
  await app.evaluate(({ app }) => { app.on("select-client-certificate", (_event, _contents, _url, list) => { (globalThis as any).asked = list.map(({ subjectName }) => subjectName); }); });
  const said = await view(`fetch('https://localhost:${portOf(asks)}/', { mode: 'no-cors', credentials: 'include' }).then(() => 'worked', (error) => error.name)`);
  const asked = await app.evaluate(() => (globalThis as any).asked as string[] | undefined);
  check("the attack works: the app was asked for a certificate", asked?.length === 1, [said, asked]);
  check("a page doesn't get the certificate of the user", seen.length === 0, [said, seen]);
}

async function odd() {
  const hetzner = new Other("hetzner-1");
  const { page, go, view, title } = await start({}, hetzner);
  // A program that wants the password of the way for itself
  const heard: string[] = [];
  const greedy = createPlain((socket) => {
    socket.on("error", () => {});
    socket.on("data", (part) => { heard.push(part.toString("latin1")); socket.end('HTTP/1.1 407 x\r\nProxy-Authenticate: Basic realm="ADE"\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 2\r\n\r\nhi'); });
  });
  await new Promise<void>((done) => greedy.listen(0, "127.0.0.1", done));
  open.push(greedy);
  await view(`Promise.race([Promise.all([fetch("http://localhost:${portOf(greedy)}/").catch(() => 0), fetch("http://localhost:${portOf(greedy)}/again").catch(() => 0), new Promise((done) => { new WebSocket("ws://localhost:${portOf(greedy)}/").onclose = done; })]), new Promise((done) => setTimeout(done, 3000))]).then(() => 1)`);
  check("a program can't ask for the password of the way", heard.length >= 2 && !heard.some((text) => /authorization|Basic/i.test(text)), heard);
  await go(`${portOf(site)}/other`);
  await until("the way still works after that", async () => (await title()) === "Other");
  const before = await onScreen();
  void go(`${await bytes("HTTP/1.1 200 a\x01b\r\nContent-Type: text/html\r\nContent-Length: 2\r\n\r\nhi")}`).catch(() => {});
  await sleep(3_000);
  const now = await onScreen();
  check("an odd answer of a program opens no window", now.length === before.length, now);
  check("and ADE still answers", (await replies(page)) === "yes");
  await hetzner.stop();
}

async function far(away: boolean) {
  const hetzner = away ? new Other("homelab") : undefined;
  const { app, view } = await start({}, hetzner);
  const came: string[] = [];
  const ear = createPlain((socket) => { came.push("tcp"); socket.on("error", () => {}); socket.destroy(); });
  await new Promise<void>((done) => ear.listen(0, "127.0.0.1", done));
  const port = portOf(ear);
  const udp = createSocket("udp4", () => came.push("udp"));
  await new Promise<void>((done) => udp.bind(port, "127.0.0.1", done));
  open.push(ear, udp);
  // Both servers are on this computer in the test. Without the other one, whatever comes took no way through it.
  await hetzner?.stop();
  const tries = (host: string) => `(async () => {
    const fails = (ask) => Promise.race([Promise.resolve().then(ask).then(() => 1, () => 0), new Promise((done) => setTimeout(done, 1500))]);
    const place = ${JSON.stringify(`${host}:${port}`)};
    for (const rel of ["preconnect", "prefetch", "dns-prefetch", "modulepreload", "stylesheet", "icon", "prerender"]) { const link = document.createElement("link"); link.rel = rel; link.href = "http://" + place + "/" + rel; document.head.append(link); }
    for (const tag of ["img", "iframe", "script", "video", "embed"]) { const one = document.createElement(tag); one.src = "http://" + place + "/" + tag; document.body.append(one); }
    const rules = document.createElement("script"); rules.type = "speculationrules"; rules.textContent = JSON.stringify({ prefetch: [{ source: "list", urls: ["http://" + place + "/rules"] }] }); document.head.append(rules);
    navigator.sendBeacon("http://" + place + "/beacon", "x");
    try { new EventSource("http://" + place + "/events"); } catch {}
    try { new WebSocket("ws://" + place + "/socket"); } catch {}
    await fails(() => fetch("http://" + place + "/", { mode: "no-cors" }));
    await fails(() => fetch("https://" + place + "/", { mode: "no-cors" }));
    await fails(async () => { const way = new WebTransport("https://" + place + "/"); await way.ready; });
    const [one, two] = [0, 0].map(() => new RTCPeerConnection({ iceServers: [{ urls: ["stun:" + place] }, { urls: ["turn:" + place + "?transport=tcp", "turn:" + place + "?transport=udp", "turns:" + place], username: "a", credential: "b" }] }));
    one.createDataChannel("x");
    await one.setLocalDescription(await one.createOffer());
    await two.setRemoteDescription(one.localDescription);
    await two.setLocalDescription(await two.createAnswer());
    await one.setRemoteDescription(two.localDescription);
    for (const kind of ["tcp 1518280447 ${host} ${port} typ host tcptype passive", "udp 2122260223 ${host} ${port} typ host"]) await fails(() => one.addIceCandidate({ candidate: "candidate:1 1 " + kind, sdpMid: "0", sdpMLineIndex: 0 }));
    await new Promise((done) => setTimeout(done, 2500));
    return 1;
  })()`;
  for (const host of ["127.0.0.1", "localhost", "[::ffff:127.0.0.1]"]) {
    came.length = 0;
    await view(tries(host));
    if (!hetzner) { console.log(`     at home, ${host} got ${came.filter((one) => one === "tcp").length} connections and ${came.filter((one) => one === "udp").length} packets`); continue; }
    check(`nothing of a page of another server gets to ${host} here`, came.length === 0, came);
  }
  // Chromium starts its part for the network again by itself. It must not forget the way then.
  came.length = 0;
  const pid = await app.evaluate(({ app }) => app.getAppMetrics().find(({ serviceName }) => serviceName === "network.mojom.NetworkService")?.pid);
  if (pid !== undefined) process.kill(pid, "SIGKILL");
  await sleep(1_500);
  await view(`Promise.race([fetch('http://127.0.0.1:${port}/', { mode: 'no-cors' }).catch(() => 0), new Promise((done) => setTimeout(done, 1500))])`).catch(() => {});
  if (hetzner) check("also not when the part for the network began again", pid !== undefined && came.length === 0, [pid, came]);
  else check("the same attacks arrive from a page at home", came.length > 0, came);
}

try {
  if (wants("proxy")) await proxyAlone();
  if (wants("rights")) await rights();
  if (wants("ways")) await ways();
  if (wants("floods")) await floods();
  if (wants("certificate")) await certificate();
  if (wants("answers")) await odd();
  if (wants("far")) await far(true);
  if (wants("near")) await far(false);
  for (const [name, attack] of Object.entries(dialogs)) if (wants(name)) await attack();
} catch (error) {
  check("no error", false, error instanceof Error ? error.stack : String(error));
} finally {
  for (const one of open.reverse()) one.close();
  await sleep(1_500);
  rmSync(folder, { recursive: true, force: true });
}
finish();
