/// <reference types="node" />
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { autostartFile, Installed, isNewer, readPlace, readRelease, startsIt, type InstalledOptions } from "../../../apps/desktop/src/installed.ts";
import { newsWords, versionWords } from "../src/installed.ts";

// What only an installed ADE can do. docs/installed-app.md is the contract.

const PROGRAM = "/opt/ADE/ade";

describe("a newer version", () => {
  it("is compared by its numbers", () => {
    for (const [a, b] of [["0.2.0", "0.1.9"], ["0.10.0", "0.9.0"], ["1.0.0", "0.99.99"], ["v0.1.1", "0.1.0"]] as const) {
      expect([isNewer(a, b), isNewer(b, a)]).toEqual([true, false]);
    }
    expect(isNewer("0.1.0", "0.1.0")).toBe(false);
    for (const wrong of ["", "1", "1.2", "1.2.3.4", "1.2.3-beta", "01.2.3", "1.2.9999999", " 1.2.3", "1.2.3\n"]) expect([isNewer(wrong, "0.0.1"), isNewer("9.9.9", wrong)], wrong).toEqual([false, false]);
  });

  it("comes only from a release for everybody", () => {
    expect(readRelease('{"tag_name":"v0.2.0","html_url":"https://example.com"}')).toBe("0.2.0");
    for (const wrong of ["", "[]", "null", "{}", '{"tag_name":2}', '{"tag_name":"0.2.0 "}', '{"tag_name":"v0.2.0","draft":true}', '{"tag_name":"v0.2.0","prerelease":true}', "x".repeat(10)]) expect(readRelease(wrong), wrong).toBeNull();
  });

  it("has a place that can't become another address", () => {
    expect(readPlace("acme/ade")).toBe("acme/ade");
    for (const wrong of ["", "acme", "acme/", "/ade", "acme/..", "acme/.", "../ade", "acme/ade/x", "acme/ade?x", "acme/ade#", "acme@evil/ade", "a b/c", 7, null]) expect(readPlace(wrong), String(wrong)).toBeUndefined();
  });
});

describe("starting with the computer", () => {
  it("knows its own file, and sees when others turned it off", () => {
    const file = autostartFile(PROGRAM);
    expect(file).toContain('\nExec="/opt/ADE/ade" --background\n');
    // So that the desktop leaves it alone when ADE is gone.
    expect(file).toContain("\nTryExec=/opt/ADE/ade\n");
    expect(startsIt(file, PROGRAM)).toBe(true);
    for (const off of ["", file.replace("/opt/ADE/ade", "/opt/other"), `${file}Hidden=true\n`, `${file}Hidden = true\n`, file.replace("enabled=true", "enabled=false"), file.replace("[Desktop Entry]", "[Other]"), `[Other]\n${file.split("\n").slice(1).join("\n")}`]) expect(startsIt(off, PROGRAM), off).toBe(false);
    // What is in another group says nothing about this one.
    expect(startsIt(`${file}[Desktop Action x]\nHidden=true\nExec=x\n`, PROGRAM)).toBe(true);
  });

  it("writes the name of its folder so that nothing in it is a command", () => {
    const strange = '/home/a b/$HOME/`id`/"x"/100%/\\n/ade';
    const file = autostartFile(strange);
    expect(file).toContain('Exec="/home/a b/\\\\$HOME/\\\\`id\\\\`/\\\\"x\\\\"/100%%/\\\\\\\\n/ade" --background');
    expect(file).toContain('\nTryExec=/home/a b/$HOME/`id`/"x"/100%/\\\\n/ade\n');
    expect(startsIt(file, strange)).toBe(true);
    expect(() => autostartFile("/opt/a\nExec=evil/ade")).toThrow();
  });
});

describe("an installed ADE", () => {
  let folder: string;
  beforeEach(() => {
    folder = mkdtempSync(join(tmpdir(), "ade-installed-"));
    mkdirSync(join(folder, "app"));
    put("0.1.0");
    writeFileSync(join(folder, "app/build.json"), '{"releases":"acme/ade"}');
    vi.spyOn(console, "error").mockImplementation(() => {});
  });
  afterEach(() => {
    vi.restoreAllMocks();
    rmSync(folder, { recursive: true, force: true });
  });
  const put = (version: string) => writeFileSync(join(folder, "app/package.json"), JSON.stringify({ version }));
  const open = (more: Partial<InstalledOptions> = {}) => new Installed({
    version: "0.1.0", app: join(folder, "app"), program: PROGRAM, env: {}, home: folder, file: join(folder, "installed.json"),
    fetch: () => Promise.resolve(new Response('{"tag_name":"v0.3.0"}')), changed: () => {}, ...more,
  });

  it("remembers what it found, and the choice not to look", async () => {
    const one = open();
    await one.look();
    expect(one.now()).toMatchObject({ newer: "0.3.0", waiting: null, looks: true, failed: false });
    expect(statSync(join(folder, "installed.json")).mode & 0o777).toBe(0o600);
    expect(open().now()).toEqual(one.now());
    one.setLooking(false);
    expect(open().now()).toMatchObject({ newer: null, looks: false });
  });

  it("says nothing about a version that is installed by now", async () => {
    const one = open();
    await one.look();
    put("0.3.0");
    expect(one.now()).toMatchObject({ newer: null, waiting: "0.3.0" });
    expect(open({ version: "0.3.0" }).now()).toMatchObject({ newer: null, waiting: null });
  });

  it("keeps what it knew when nobody answers, and never reads an endless answer", async () => {
    await open().look();
    const endless = () => Promise.resolve(new Response(new ReadableStream({ pull: (out) => out.enqueue(new Uint8Array(100_000)) })));
    for (const fetch of [() => Promise.reject(new Error("no network")), () => Promise.resolve(new Response("", { status: 503 })), endless]) {
      const one = open({ fetch });
      await one.look();
      expect(one.now()).toMatchObject({ newer: "0.3.0", failed: true });
    }
  });

  it("offers nothing that it can't do", () => {
    writeFileSync(join(folder, "app/build.json"), '{"releases":"https://example.com/x"}');
    writeFileSync(join(folder, "installed.json"), '{"looks":"yes","found":"<b>","lookedAt":"now"}');
    const one = open({ program: undefined });
    expect(one.now()).toEqual({ autostart: null, looks: null, newer: null, waiting: null, lookedAt: null, failed: false });
    expect(one.page()).toBeUndefined();
    expect(() => one.setLooking(true)).toThrow();
    expect(() => one.setAutostart(true)).toThrow();
  });

  it("puts its file where the desktop looks, and tells of each change once", () => {
    const changed = vi.fn();
    const config = join(folder, "config");
    const one = open({ env: { XDG_CONFIG_HOME: config }, changed });
    one.setAutostart(true);
    one.tell();
    expect(changed).toHaveBeenCalledTimes(1);
    expect(readFileSync(join(config, "autostart/ade.desktop"), "utf8")).toBe(autostartFile(PROGRAM));
    one.setAutostart(false);
    expect(one.now().autostart).toBe(false);
    // A place that isn't a whole path doesn't count.
    open({ env: { XDG_CONFIG_HOME: "config" } }).setAutostart(true);
    expect(readFileSync(join(folder, ".config/autostart/ade.desktop"), "utf8")).toBe(autostartFile(PROGRAM));
  });
});

describe("the words about it", () => {
  const now = { autostart: false, looks: true, newer: null, waiting: null, lookedAt: 5, failed: false };
  const words = (more: object) => versionWords({ ...now, ...more }, "0.1.0", () => "today 12:00");
  it("say what to do, and never more than is known", () => {
    expect(words({})).toBe("There is no newer version. The last look was today 12:00");
    expect(words({ lookedAt: null })).toBe("");
    expect(words({ failed: true })).toBe("GitHub did not answer. The last look was today 12:00");
    expect(words({ looks: false })).toBe("");
    expect(words({ looks: null, lookedAt: null })).toBe("");
    expect(words({ newer: "0.2.0", failed: true })).toBe("ADE 0.2.0 is here. You have 0.1.0");
    expect(words({ newer: "0.3.0", waiting: "0.2.0" })).toBe("ADE 0.2.0 is installed. Quit and open ADE to use it. ADE 0.3.0 is here");
    expect([newsWords(null), newsWords(now), newsWords({ ...now, newer: "0.2.0" }), newsWords({ ...now, waiting: "0.2.0" })]).toEqual([undefined, undefined, "ADE 0.2.0 is here", "ADE 0.2.0 is installed"]);
  });
});
