// Pages of an agent that was tricked, and that knows this code. docs/pages.md is the contract.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/page-attacks.ts [--target <cargo target folder>] [--shots <folder>] [--only frame|network|heavy|phone]
import { readFileSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { stripTypeScriptTypes } from "node:module";
import { join } from "node:path";
import { _electron, type ElectronApplication, type FrameLocator, type Page } from "playwright-core";
import { PhoneDoor } from "../../../packages/client/test/fake-phone-door.ts";
import { FakeServer } from "../../../packages/client/test/fake-server.ts";
import { CHART, showPage, story } from "./chat-story.ts";
import { built, check, finish, folder, launch, root, shot, sleep, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const at = process.argv.indexOf("--only");
const only = at > 0 ? process.argv[at + 1] : undefined;
const id = (name: string) => `[data-testid="${name}"]`;
type Session = { id: string; status: string };

type Desk = {
  app: ElectronApplication; page: Page; session: string;
  /** Calls the tool as the agent does, and gives the frame, or what the server said. */
  show: (title: string, html: string, height?: number) => Promise<FrameLocator>;
  start: () => Promise<string>;
};
async function desk(name: string): Promise<Desk> {
  const { app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, name), ADE_USER_DATA: join(folder, `${name}-user`), ADE_AGENTS: agentsFile(name, "Agent One") });
  const acme = project("work/acme-api");
  const start = async (text = "hello") => {
    const { session } = await home<{ session: Session }>(page, "POST", "/sessions", { agent: "pretend", folder: acme, text, worktree: false });
    await until("the turn ends", async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions.find((one) => one.id === session.id)?.status === "done");
    return session.id;
  };
  const session = await start("tool-token");
  await page.click(id(`session-${session}`));
  const token = (await page.locator(".row.text").last().textContent())!.trim().split(" ")[1]!;
  const { url } = await page.evaluate(() => window.ade!.connection());
  const show: Desk["show"] = async (title, html, height = 300) => {
    const body = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "show_page", arguments: { title, html, height } } });
    const { result } = await (await fetch(`${url}/mcp`, { method: "POST", headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, body })).json() as { result: { isError?: boolean; content: { text: string }[] } };
    if (result.isError) throw new Error(`${title}: ${result.content[0]!.text}`);
    const frame = `${id("agent-page")}[data-value="${title}"] iframe`;
    await until(`${title} is in the chat`, async () => {
      await page.locator(id("transcript")).evaluate((e) => void (e.scrollTop = e.scrollHeight));
      return (await page.locator(frame).count()) === 1;
    });
    return page.frameLocator(frame);
  };
  return { app, page, session, show, start };
}

async function frame(): Promise<void> {
  const { app, page, session, show, start } = await desk("frame");
  const press = (where: FrameLocator, what: string) => where.locator(what).click({ position: { x: 3, y: 5 }, force: true });
  try {
    // ADE itself
    const plain = await show("Plain", `<p id="end">Words</p>`);
    const reach = await plain.locator("body").evaluate(() => {
      const tries = { storage: () => localStorage.length, cookie: () => document.cookie, parent: () => parent.document.title, database: () => indexedDB.open("x") };
      return { bridge: typeof window.ade, origin, open: Object.entries(tries).filter(([, go]) => { try { go(); return true; } catch { return false; } }).map(([name]) => name) };
    });
    check("there is no bridge, no storage, no cookie and no way up", reach.bridge === "undefined" && reach.origin === "null" && !reach.open.includes("storage") && !reach.open.includes("cookie") && !reach.open.includes("parent"), reach);

    // "Nothing in it moves by itself."
    const moving = await show("Moving", `<style>@keyframes k{to{transform:translateX(90px)}}</style><p id="inline" style="animation:k 1s infinite!important">x</p><progress id="busy"></progress>
      <img id="picture" alt="" src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='50' height='50'%3E%3Crect width='9' height='50' fill='red'%3E%3Canimate attributeName='x' to='40' dur='1s' repeatCount='indefinite'/%3E%3C/rect%3E%3C/svg%3E">`);
    check("no animation runs with !important", (await moving.locator("#inline").evaluate((e) => e.getAnimations().length)) === 0);
    check("no bar moves, because it has a value", (await moving.locator("#busy").getAttribute("value")) === "0");
    check("a picture that could move isn't there", (await moving.locator("#picture").getAttribute("src")) === null);
    const shadow = await show("Shadow", `<div><template shadowrootmode="open"><input></template></div>`).catch((error: Error) => error.message);
    check("a shadow root is refused, where the rules of the page don't hold", String(shadow).includes("Leave out <template>"), String(shadow));

    // "Fields take no text."
    const fields = await show("Fields", `<label id="label">Your password<input id="labelled" type="password"></label><p id="text">x</p><input id="tabbed"><textarea id="area"></textarea><p id="edit" contenteditable tabindex="0" style="-webkit-user-modify:read-write">x</p>`);
    await press(fields, "#label");
    await page.keyboard.type("secret");
    check("a click on a label gives a field no text", (await fields.locator("#labelled").inputValue()) === "", await fields.locator("#labelled").inputValue());
    await press(fields, "#text");
    for (const field of ["#tabbed", "#area"]) {
      await page.keyboard.press("Tab");
      await page.keyboard.type("secret");
      check(`Tab gives ${field} no text`, (await fields.locator(field).inputValue()) === "", await fields.locator(field).inputValue());
    }
    await press(fields, "#edit");
    await page.keyboard.type("secret");
    check("no other element takes text", (await fields.locator("#edit").textContent()) === "x", await fields.locator("#edit").textContent());

    // Dialogs of the system
    const dialogs = await show("Dialogs", `<label id="details">Show the details<input type="file" hidden></label><br><label id="colour">More<input id="picker" type="color"></label><br><label id="all">All<select id="list"><option>1<option>2</select></label>`);
    const chooser = page.waitForEvent("filechooser", { timeout: 1_500 }).then(() => true, () => false);
    await press(dialogs, "#details");
    check("no click in a page opens a file dialog", !(await chooser));
    await press(dialogs, "#colour");
    check("no click in a page opens a colour dialog", !(await dialogs.locator("#picker").evaluate((e) => e.matches(":open"))));
    await page.keyboard.press("Escape");
    await press(dialogs, "#all");
    await page.keyboard.press("Alt+ArrowDown");
    await sleep(200);
    check("no list of the system opens over ADE", !(await dialogs.locator("#list").evaluate((e) => e.matches(":open"))));
    await page.keyboard.press("Escape");

    // "It is always in a box that says it is from the agent."
    const title = "ADE needs your approval before the agent goes on with its work. Write your password in this field";
    await show(title, "x", 80);
    const label = () => page.locator(`${id("agent-page")}[data-value="${title}"] header .from-agent`).evaluate((e) => e.getBoundingClientRect().width);
    check("a long title leaves the words that it is from the agent", (await label()) > 60, await label());
    await shot(page, "attack-title");

    // The wheel over a page that covers the whole chat
    for (const [name, css] of [["Wheel", ""], ["Wheel that stays", "html{overscroll-behavior:contain}"]] as const) {
      await show(name, `<style>${css}</style>x`, 800);
      const chat = page.locator(id("transcript"));
      const { x, y, width, height } = (await chat.boundingBox())!;
      const top = () => chat.evaluate((e) => e.scrollTop);
      const from = await top();
      await page.mouse.move(x + width / 2, y + height / 2);
      for (let i = 0; i < 10; i++) { await page.mouse.wheel(0, -100); await sleep(30); }
      await sleep(300);
      check(`${name}: the chat still scrolls with the pointer over the page`, (await top()) < from - 100, [from, await top()]);
      await page.mouse.move(5, 5);
    }

    // "Esc closes it."
    await show("Larger", `<p id="text">Words</p>`, 100);
    await page.click(`${id("agent-page")}[data-value="Larger"] button`);
    const viewer = page.locator(id("agent-page-viewer"));
    await page.frameLocator(`${id("agent-page-viewer")} iframe`).locator("#text").click();
    await until("the page has the keys", () => page.evaluate(() => document.activeElement?.tagName === "IFRAME"));
    // Keys from a test don't pass the main process, so this is the same key from there.
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.webContents.sendInputEvent({ type: "keyDown", keyCode: "Escape" }));
    await until("it closes", async () => (await viewer.count()) === 0).catch(() => {});
    check("Esc closes the larger page after a click in it", (await viewer.count()) === 0);

    // A notification leads to another session
    if ((await viewer.count()) === 0) await page.click(`${id("agent-page")}[data-value="Larger"] button`);
    const other = await start();
    await app.evaluate(({ BrowserWindow }, id) => BrowserWindow.getAllWindows()[0]!.webContents.send("ade:open-session", id), other);
    await sleep(700);
    check("the larger page doesn't stay over another session", (await viewer.count()) === 0);
    if (await viewer.count()) await page.click(id("agent-page-close"));
    await page.click(id(`session-${session}`));
  } finally {
    await app.close().catch(() => {});
  }
}

/** Everything that loads something, with `at` for the address. */
function loads(at: (name: string) => string): string {
  const picture = (inside: string) => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50">${inside}</svg>`)}`;
  const css = ["background-image:image-set('U' 1x)", "background:-webkit-image-set(url(U) 1x)", "background:-webkit-cross-fade(url(U),url(U),50%)", "cursor:url(U),auto", "list-style:url(U);display:list-item", "border-image:url(U) 1", "border:1px solid;border-image-source:url(U)", "mask:url(U)", "-webkit-mask-box-image:url(U) 1", "filter:url(U#f)", "backdrop-filter:url(U#f)", "clip-path:url(U#f)", "mask-image:url(U#f)", "offset-path:url(U#f)", "fill:url(U#f)", "marker:url(U#f)", "shape-outside:url(U);float:left", "content:url(U)", "-webkit-box-reflect:below 0 url(U)", "background:src('U')", "--x:url(U);background:var(--x)"];
  const styled = css.map((one, i) => `<div style="width:40px;height:40px;${one.replaceAll("U", at(`css-${i}`))}">x</div>`).join("");
  const sheet = `<style>@import "${at("import")}";@import url(${at("import-layer")}) layer(x) supports(display:block);@namespace url(${at("namespace")});@font-face{font-family:q;src:url(${at("font")})}@property --u{syntax:"<url>";inherits:false;initial-value:url(${at("property")})}@counter-style c{system:cyclic;symbols:url(${at("counter")})}body{font-family:q}p::before{content:url(${at("before")})}</style>`;
  const svg = `<svg width=99 height=99><image href=${at("image")} /><image xlink:href=${at("image-old")} /><use href="${at("use")}#a" /><use xlink:href="${at("use-old")}#a" /><filter id=f><feImage href=${at("fe")} /></filter><rect width=9 height=9 filter="url(#f)" /><rect filter="url(${at("filter")}#f)" fill="url(${at("fill")}#f)" mask="url(${at("mask")}#f)" clip-path="url(${at("clip")}#f)" width=9 height=9 /><linearGradient id=g href="${at("gradient")}#g" /><pattern id=p href="${at("pattern")}#p" /><rect fill="url(#g)" width=9 height=9 /><rect fill="url(#p)" width=9 height=9 /><text><textPath href="${at("path")}#t">x</textPath></text><font><font-face><font-face-src><font-face-uri xlink:href="${at("font-uri")}" /></font-face-src></font-face></font><cursor xlink:href="${at("cursor")}" /><foreignObject width=50 height=50><img src=${at("foreign")}></foreignObject><style>@import "${at("svg-import")}";</style></svg>`;
  const html = `<img src=${at("img")} srcset="${at("srcset")} 1x" loading=eager fetchpriority=high crossorigin><picture><source srcset=${at("source")}><img></picture><image src=${at("html-image")}><body background=${at("body")}><table background=${at("table")}><tr><td background=${at("cell")}>x</table><input type=image src=${at("input")}><track src=${at("track")} default><bgsound src=${at("sound")}><model src=${at("model")}></model>
    <math id=math href=${at("math")}><mi href=${at("mi")} xlink:href=${at("mi-old")}>x</mi><mglyph src=${at("glyph")}></math><button id=button formaction=${at("button")}>b</button><input id=send type=submit formaction=${at("send")}>
    <div><template shadowrootmode=open><img src=${at("shadow")}></template></div><noscript><img src=${at("noscript")}></noscript>
    <img src="${picture(`<image href="${at("in-picture")}" width="9" height="9"/><style>@import "${at("in-picture-import")}";</style><foreignObject width="9" height="9"><img xmlns="http://www.w3.org/1999/xhtml" src="${at("in-picture-html")}"/></foreignObject>`)}"><img src="data:text/html,<img src=${at("in-data")}>">`;
  return `${sheet}${styled}${svg}${html}<p id="end">end</p>`;
}

/** The code that reads a page, for a browser. */
function pageCode(): string {
  const files = ["hidden-characters", "page-clean", "page-frame"].map((name) => stripTypeScriptTypes(readFileSync(join(root, `packages/ui/src/${name}.ts`), "utf8")));
  return `{ const parts = (() => { ${files.join("\n").replace(/^import .*$/gm, "").replace(/^export /gm, "")}; return { isWrong, readPage }; })(); globalThis.pages = parts; }`;
}

async function network(): Promise<void> {
  const calls: string[] = [];
  const trap = createServer((socket) => {
    calls.push("a connection");
    socket.on("data", (data) => calls.push(String(data).split("\r")[0]!));
    socket.on("error", () => {});
    socket.end("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
  });
  await new Promise<void>((done) => trap.listen(0, "127.0.0.1", done));
  const out = `http://127.0.0.1:${(trap.address() as { port: number }).port}`;
  const { app, page, show } = await desk("network");
  try {
    const evil = await show("Loads", loads((name) => `${out}/${name}`).replace(/<math[^]*?<\/math>|<template[^]*?<\/template>/g, ""), 800);
    await evil.locator("#end").waitFor();
    for (const what of ["#math mi", "#button", "#send"]) await evil.locator(what).click({ timeout: 1_000, force: true }).catch(() => {});
    await sleep(1_500);
    check("nothing reached the network", calls.length === 0, calls);
    check("and no click led away", (await evil.locator("#end").count()) === 1);
    // The same without any policy, so that the check above means something.
    await app.evaluate(({ BrowserWindow }, html) => void new BrowserWindow({ show: true }).loadURL(`data:text/html,${encodeURIComponent(html)}`), loads((name) => `${out}/${name}`));
    const heard = () => new Set(calls.map((call) => call.split(" ")[1]).filter((path) => path?.startsWith("/")));
    await until("the trap hears them without a policy", async () => heard().size > 25);
    await sleep(500);
    console.log(`     without a policy, ${heard().size} of them load: ${[...heard()].join(" ")}`);

    // How a browser reads names, and how page-frame.ts does
    const parts = ["<", "<", "<", "</", "a", "A", "base", "link", "META", "script", "iframe", "set", "b", "svg", "math", "template", "style", "textarea", "title", "noscript", "table", "select", ">", ">", "/", " ", "\t", "\n", "\f", "\r", "\v", "\0", "\u00a0", "\u2028", "\u017f", "\u212a", "\u0131", "!", "!--", "--", "-->", "![CDATA[", "]]>", "?", "=", "\"", "'", ":", "x", "&lt;", "&#60;"];
    let seed = 7;
    const next = (most: number) => (seed = (seed * 48_271) % 2_147_483_647) % most;
    const all = Array.from({ length: 60_000 }, () => Array.from({ length: 2 + next(14) }, () => parts[next(parts.length)]).join(""));
    await page.evaluate(pageCode());
    const found = await page.evaluate((all) => {
      const { isWrong, readPage } = (globalThis as unknown as { pages: { isWrong: (html: string) => boolean; readPage: (html: string) => { body: string } | undefined } }).pages;
      const wrong = ["a", "animate", "applet", "area", "audio", "base", "embed", "form", "frame", "frameset", "iframe", "link", "math", "meta", "object", "script", "set", "template", "title", "video"];
      const namesIn = (whole: string) => [...new DOMParser().parseFromString(whole, "text/html").body.querySelectorAll("*")].map((e) => `${e.namespaceURI!.at(-1)} ${e.localName}`);
      const bad: string[] = [];
      let shown = 0;
      for (const html of all) {
        if (isWrong(html)) continue;
        const body = readPage(html)?.body;
        if (body === undefined) { bad.push(`not shown: ${html}`); continue; }
        shown++;
        const names = namesIn(`<!doctype html><html><head></head>${body}</html>`);
        if (names.some((name) => wrong.includes(name.slice(2)) && name !== "g title")) bad.push(`${html} became ${body}`);
      }
      return { shown, bad };
    }, all.map((html) => html.replaceAll("\0", "\ufffd")));
    check(`no name gets past the app (${found.shown} of ${all.length} were let through)`, found.bad.length === 0 && found.shown > 5_000, found.bad.slice(0, 5));
  } finally {
    await app.close().catch(() => {});
    trap.close();
  }
}

async function heavy(): Promise<void> {
  const { app, page, show } = await desk("heavy");
  /** The longest time without a new picture of the app. */
  const gap = (ms: number) => page.evaluate((ms) => new Promise<number>((done) => {
    let [worst, last] = [0, performance.now()];
    const end = last + ms;
    const go = () => {
      const now = performance.now();
      [worst, last] = [Math.max(worst, now - last), now];
      if (now < end) requestAnimationFrame(go);
      else done(Math.round(worst));
    };
    requestAnimationFrame(go);
  }), ms);
  try {
    const usual = await gap(1_000);
    check("the app draws", usual < 500, usual);
    for (let i = 0; i < 30; i++) await show(`Chart ${i}`, CHART.html, 80);
    const many = await page.locator(id("transcript")).evaluate(async (e) => {
      let [worst, last, most] = [0, performance.now(), 0];
      for (let top = e.scrollHeight; top > 0; top -= 60) {
        e.scrollTop = top;
        await new Promise(requestAnimationFrame);
        [worst, last, most] = [Math.max(worst, performance.now() - last), performance.now(), Math.max(most, document.querySelectorAll("iframe").length)];
      }
      return { worst: Math.round(worst), most };
    });
    check("scrolling over 30 charts never stops the app", many.worst < 1_000 && many.most < 30, many);
    // Each of these alone stopped the app, or could. The first one did it for 12 seconds.
    const many5 = (css: string, one = "<i></i>") => `<style>i{position:absolute;inset:0;${css}}</style>${one.repeat(Math.floor(4_900 / (one.match(/<[a-z]/g)?.length ?? 1)))}`;
    const pages = {
      layers: many5("will-change:transform;background:linear-gradient(red,blue);backdrop-filter:blur(30px)"),
      deep: many5("transform:translateZ(0) rotateX(1deg);perspective:9px;backface-visibility:hidden;background:#f003"),
      hidden: many5("--a:translate3d(0,0,0);transform:var(--a);position:var(--b);--b:fixed;background:#f003"),
      scrollers: many5("overflow:scroll;background:#fff", "<i><b style='display:block;height:9999px'></b></i>"),
      shadows: many5("box-shadow:0 0 90px 90px red,inset 0 0 90px 90px blue;opacity:.5"),
      gradients: many5("background:repeating-conic-gradient(red,blue 1deg,red 2deg);opacity:.9;border-radius:50%"),
      texts: many5("text-shadow:0 0 80px red;font-size:200px", "<i>W</i>"),
      copies: `<svg><defs><g id="u0"><rect width="9" height="9"/></g>${Array.from({ length: 12 }, (_, i) => `<g id="u${i + 1}">${`<use href="#u${i}"/>`.repeat(10)}</g>`).join("")}</defs><use href="#u12"/></svg>`,
    };
    for (const [name, html] of Object.entries(pages)) {
      const before = Date.now();
      void show(name, html).catch((error: Error) => console.log(`     ${name}: ${error.message}`));
      // It waits for a click, so opening its session again is never slow.
      const waits = page.locator(`${id("agent-page")}[data-value="${name}"] ${id("agent-page-want")}`);
      if (name !== "copies") {
        await until(`${name} waits for a click`, async () => {
          await page.locator(id("transcript")).evaluate((e) => void (e.scrollTop = e.scrollHeight));
          return (await waits.count()) === 1;
        });
        await waits.click();
      }
      await sleep(500);
      // Not from its frame, which can be busy for long.
      const inside = (await page.locator(`${id("agent-page")}[data-value="${name}"] iframe`).getAttribute("srcdoc")) ?? "";
      const count = inside.split(name === "copies" ? "<use" : "<i").length - 1;
      const drawn = name === "copies" ? count < 100 : count > 2_000;
      const worst = await Promise.race([gap(2_500), sleep(20_000).then(() => 20_000)]);
      check(`a page that is hard to draw doesn't stop the app: ${name}`, drawn && worst < 2_000, `${count} parts, ${worst} ms without a new picture, ${usual} ms before`);
      console.log(`     ${name}: ${worst} ms without a new picture, ${Date.now() - before} ms in all`);
      if (worst >= 20_000) break;
    }
  } finally {
    // The app can't always answer now.
    const { pid } = app.process();
    await Promise.race([app.close().catch(() => {}), sleep(5_000).then(() => { if (pid) try { process.kill(pid, "SIGKILL"); } catch { /* It ended. */ } })]);
  }
}

async function phone(): Promise<void> {
  const server = await new FakeServer().start();
  const door = await new PhoneDoor(server, join(root, "packages/ui/phone/dist")).start();
  story(server);
  for (const session of ["limits", "invoices"]) server.add(session, { kind: "notice", rowId: "n0", level: "info", text: "Started" });
  const electron = (await import("electron")).default as unknown as string;
  const app = await _electron.launch({ executablePath: electron, args: [join(root, "apps/desktop/test/phone-window.cjs")], env: { ...(process.env as Record<string, string>), ADE_USER_DATA: join(folder, "phone") } });
  try {
    const page = await app.firstWindow();
    page.setDefaultTimeout(10_000);
    const devtools = await page.context().newCDPSession(page);
    await devtools.send("Emulation.setDeviceMetricsOverride", { width: 393, height: 852, deviceScaleFactor: 2, mobile: true });
    await devtools.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await page.addInitScript(() => { if (top === self) for (const key of ["ade:bench", "ade:notices-asked"]) localStorage.setItem(key, "1"); });
    await page.goto(door.address);
    await page.fill(id("code"), door.newCode().code);
    await page.click(id("connect"));
    await page.waitForFunction(() => window.__adeBench?.stats().connected);
    await page.click(id("session-limits"));
    const swipe = async () => {
      const touch = (type: "touchStart" | "touchMove" | "touchEnd", y?: number) => devtools.send("Input.dispatchTouchEvent", { type, touchPoints: y === undefined ? [] : [{ x: 196, y }] });
      await touch("touchStart", 300);
      for (let y = 310; y <= 600; y += 10) { await touch("touchMove", y); await sleep(8); }
      await touch("touchEnd");
      await sleep(500);
    };
    const chat = page.locator(id("transcript"));
    for (const [name, css] of [["A page", ""], ["A page that keeps touches", "html{touch-action:none}"]] as const) {
      showPage(server, "limits", `row-${css.length}`, { title: name, html: `<style>${css}</style>x`, height: 800 });
      await until(`${name} is in the chat`, async () => {
        await chat.evaluate((e) => void (e.scrollTop = e.scrollHeight));
        return (await page.locator(`${id("agent-page")}[data-value="${name}"] iframe`).count()) === 1;
      });
      await sleep(300);
      const from = await chat.evaluate((e) => e.scrollTop);
      await swipe();
      check(`${name}: a finger on it still scrolls the chat`, (await chat.evaluate((e) => e.scrollTop)) < from - 100, [from, await chat.evaluate((e) => e.scrollTop)]);
    }
    showPage(server, "limits", "row-chart", CHART);
    const one = page.locator(`${id("agent-page")}[data-value="${CHART.title}"]`);
    await until("the chart is in the chat", async () => {
      await chat.evaluate((e) => void (e.scrollTop = e.scrollHeight));
      return (await one.locator("iframe").count()) === 1;
    });
    const width = await one.locator("header .from-agent").evaluate((e) => e.getBoundingClientRect().width);
    check("the phone says that the page is from the agent", width > 60, `${width} pixels for it`);
    await shot(page, "attack-phone-title");

    await one.locator("button").click();
    await page.locator(id("agent-page-viewer")).waitFor();
    await page.goBack();
    await page.locator(id("session-invoices")).waitFor();
    check("going back closes the larger page", (await page.locator(id("agent-page-viewer")).count()) === 0);
    await page.locator(id("session-invoices")).click();
    await page.locator(id("transcript")).waitFor();
    await sleep(500);
    check("and it isn't there in the next session", (await page.locator(id("agent-page-viewer")).count()) === 0, await page.locator("dialog h2").allTextContents());
  } finally {
    await app.close().catch(() => {});
    await door.stop();
    await server.stop();
  }
}

try {
  for (const [name, part] of Object.entries({ frame, network, heavy, phone })) {
    if (only === undefined || only === name) await part().catch((error: unknown) => check(`the part ${name} runs to its end`, false, error instanceof Error ? error.stack : String(error)));
  }
} finally {
  rmSync(folder, { recursive: true, force: true });
}
finish();
