import type { AgentWay, MarketAgent, MarketApp, MarketPick } from "@ade/client";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { agentNeedsUser, agentState, agentWarnings, appTexts, appWarnings, CATEGORIES, categoryName, entriesOf, entryFinder, hasAgent, hashText, isSameApp, listWords, openedAgent, searchMarket, sourceText, wayCommand, webText } from "../src/market-words.ts";

const app = (more: Partial<MarketApp> = {}): MarketApp => ({
  id: "io.github.acme/tickets", name: "Acme Tickets", version: "1.4.2", about: "Tickets of a team", publisher: "github.com/acme", looksLike: null, elsewhere: null,
  website: null, repository: null, ways: [], left: [], hidden: false, pick: null, ...more,
});
const pick: MarketPick = { category: "coding", developer: "Acme", website: null, privacy: null, terms: null, logo: "acme", examples: [] };
const npx = (version: string) => ({ command: "npx", args: ["-y", `@acme/tickets@${version}`] });
const program: AgentWay = { kind: "program", url: "https://acme.example/acme.tar.gz", sha256: "ab", command: "bin/acme", args: ["--acp"], env: {} };
const agent = (more: Partial<MarketAgent> = {}): MarketAgent => ({
  id: "acme", name: "Acme", version: "2.0.0", about: "Writes code", authors: [], license: "", website: null, repository: null, looksLike: null, hidden: false, icon: null,
  way: program, needs: null, print: "p", asks: false, ofFile: false, gone: false, update: false, installed: null, job: null, failed: null, ...more,
});
const installed = { version: "1.0.0", way: program, at: 0, sha256: "ab", skippedScripts: false };

describe("an app of the registry", () => {
  it("is the same app after an update, and not because of its name", () => {
    const one = app({ ways: [{ place: npx("1.4.2"), fields: [] }, { place: { url: "https://acme.example/mcp" }, fields: [] }] });
    expect(isSameApp(one, npx("1.5.0"))).toBe(true);
    expect(isSameApp(one, { url: "https://acme.example/mcp/" })).toBe(true);
    expect(isSameApp(one, { command: "npx", args: ["-y", "@other/tickets@1.4.2"] })).toBe(false);
    expect(isSameApp(one, { url: "https://acme.example/other" })).toBe(false);
  });
  it("gives the dialog its fields, with what it says about them", () => {
    const fields = [{ name: "KEY", about: "From your settings", required: true, secret: true, value: null, before: "Bearer ", after: "" }, { name: "REGION", about: "", required: false, secret: false, value: "eu", before: "", after: "" }];
    expect(entriesOf(app({ ways: [{ place: npx("1.4.2"), fields }] }))).toEqual([{ name: "Acme Tickets", place: npx("1.4.2"), fields: [
      { name: "KEY", value: undefined, before: "Bearer ", after: "", about: "From your settings", optional: false },
      { name: "REGION", value: "eu", before: "", after: "", about: "", optional: true },
    ] }]);
  });
  it("is found by all the words", () => {
    const all = [app(), app({ id: "b", name: "Boards", about: "Plans" })];
    expect(searchMarket(all, "  TEAM acme ", appTexts)).toEqual([all[0]]);
    expect(searchMarket(all, "team boards", appTexts)).toEqual([]);
    expect(searchMarket(all, " ", appTexts)).toBe(all);
  });
  it("has a warning for each thing that one should know", () => {
    expect(appWarnings(app())).toEqual([]);
    expect(appWarnings(app({ looksLike: "notion.com", hidden: true, elsewhere: "tools.example" })).map((text) => text.slice(0, 20))).toEqual(["Not from notion.com. ", "Its texts have hidden", "From github.com/acme, "].map((text) => text.slice(0, 20)));
    // ADE has looked at this address before.
    expect(appWarnings(app({ elsewhere: "tools.example", pick }))).toEqual([]);
  });
});

describe("a connected app", () => {
  const ways = [{ place: { url: "https://acme.example/mcp" }, fields: [] }];
  it("is known by its place, as the chosen one first", () => {
    const [found, chosen] = [app({ ways }), app({ id: "example.acme/mcp", ways, pick })];
    expect(entryFinder([found, chosen])({ url: "https://acme.example/mcp/" })).toBe(chosen);
    expect(entryFinder([chosen, found])({ url: "https://acme.example/mcp" })).toBe(chosen);
    expect(entryFinder([found])({ url: "https://acme.example/other" })).toBeUndefined();
  });
  it("is never one that uses the name of somebody else", () => {
    const at = { url: "https://acme.example/mcp" };
    const real = app({ id: "example.acme/mcp", ways });
    for (const other of [{ looksLike: "notion.com" }, { elsewhere: "acme.example" }, { hidden: true }]) {
      expect(entryFinder([app({ ways, ...other })])(at)).toBeUndefined();
      expect(entryFinder([app({ ways, ...other }), real])(at)).toBe(real);
    }
  });
  it("is nobody when two name the same package, and none of them is chosen", () => {
    const ways = [{ place: npx("1.4.2"), fields: [] }];
    const [one, other, chosen] = [app({ ways }), app({ ways, publisher: "github.com/somebody" }), app({ ways, pick })];
    expect(entryFinder([one, { ...one, id: "io.github.acme/again" }])(npx("1.4.2"))).toBe(one);
    expect(entryFinder([one, other])(npx("1.4.2"))).toBeUndefined();
    expect(entryFinder([one, other, chosen])(npx("1.4.2"))).toBe(chosen);
    expect(entryFinder([chosen, other])(npx("1.4.2"))).toBe(chosen);
  });
});

describe("the chosen apps", () => {
  const picks = JSON.parse(readFileSync(new URL("../../../crates/ade-daemon/src/market/picks.json", import.meta.url), "utf8")) as (MarketPick & { id: string })[];
  const logos = new URL("../src/logos/", import.meta.url);
  it("each have a category and a logo", () => {
    expect(picks.filter(({ category }) => !CATEGORIES.some(([id]) => id === category))).toEqual([]);
    expect(picks.filter(({ logo }) => !existsSync(new URL(`${logo}.webp`, logos)))).toEqual([]);
    expect(CATEGORIES.filter(([id]) => !picks.some(({ category }) => category === id))).toEqual([]);
  });
  it("use every logo that is there", () => {
    expect(readdirSync(logos).filter((file) => !picks.some(({ logo }) => file === `${logo}.webp`))).toEqual([]);
  });
  it("say where their pages are in short", () => {
    expect([webText("https://www.acme.example/legal/privacy/"), webText("https://acme.example"), categoryName("data")]).toEqual(["acme.example/legal/privacy", "acme.example", "Data"]);
  });
});

it("says how old a list is, and why", () => {
  const when = () => "2 h ago";
  expect(listWords({ readAt: 1, problem: null }, when)).toBe("This is the list from 2 h ago.");
  expect(listWords({ readAt: null, problem: "busy" }, when)).toBe("The registry is busy. This is the list that came with ADE.");
});

describe("an agent of the registry", () => {
  it("says where it comes from, what it runs, and who compares it", () => {
    const npm: AgentWay = { kind: "npm", package: "@acme/cli", version: "1.2.3", args: ["a b"], env: {} };
    const uv: AgentWay = { kind: "uv", package: "acme", version: "1.2.3", args: [], env: {} };
    expect([program, npm, uv].map(sourceText)).toEqual(["https://acme.example/acme.tar.gz", "@acme/cli 1.2.3 of npm", "acme 1.2.3 of PyPI"]);
    expect([program, npm, uv].map(wayCommand)).toEqual(["bin/acme --acp", "@acme/cli 'a b'", "uvx acme==1.2.3"]);
    expect([program, npm, uv, { ...program, sha256: null }].map((way) => hashText(way, "Acme").sure)).toEqual([true, true, true, false]);
  });
  it("has one state", () => {
    const words = (more: Partial<MarketAgent>) => agentState(agent(more))?.words;
    expect(words({})).toBeUndefined();
    expect(words({ way: null })).toBe("Not for this system");
    expect(words({ needs: "node" })).toBe("Node.js not found");
    expect(words({ installed })).toBe("Installed");
    expect(words({ installed, needs: "node" })).toBe("Installed");
    expect(words({ installed, update: true })).toBe("2.0.0 is available");
    expect(words({ installed, update: true, failed: { code: "hash", words: "" } })).toBe("Wrong hash");
    expect(words({ ofFile: true, installed })).toBe("From agents.json");
    expect(words({ job: { stage: "downloads", done: 1_500_000, total: 3_000_000 }, failed: { code: "npm", words: "" } })).toBe("Downloading, 1.5 MB of 3.0 MB");
    expect(words({ job: { stage: "downloads", done: 1, total: null } })).toBe("Downloading");
  });
  it("is on the server from the start of the installation on", () => {
    const job = { done: 0, total: null };
    expect([{}, { installed }, { ofFile: true }, { job: { ...job, stage: "waits" as const } }, { job: { ...job, stage: "removes" as const } }].map((more) => hasAgent(agent(more)))).toEqual([false, true, true, true, false]);
  });
  it("stays in its dialog as the user saw it", () => {
    const seen = agent();
    const job = { stage: "downloads" as const, done: 1, total: 2 };
    expect(openedAgent(seen, { ...seen, job })).toEqual({ agent: { ...seen, job }, changed: false });
    const other = agent({ print: "q", version: "3.0.0", authors: ["Somebody"], installed, update: true, way: { ...program, args: ["--other"] } });
    expect(openedAgent(seen, other)).toEqual({ agent: { ...seen, installed }, changed: true });
    expect(openedAgent(seen, undefined).changed).toBe(true);
  });
  it("needs the user when something went wrong, or an update is there", () => {
    expect([{}, { installed }, { installed, update: true }, { installed, gone: true }, { gone: true }, { failed: { code: "npm", words: "" } }].map((more) => agentNeedsUser(agent(more)))).toEqual([false, false, true, true, false, true]);
    expect(agentWarnings(agent({ looksLike: "Claude Agent", hidden: true, gone: true }))).toHaveLength(3);
  });
});
