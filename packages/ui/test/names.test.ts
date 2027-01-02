import type { Names, Server } from "@ade/client";
import { describe, expect, it } from "vitest";
import { chipsIn, toField, toSend } from "../src/chosen.ts";
import { matchNames, nameItems, type Chosen } from "../src/names.ts";

const server = (key: string, name: string, state: Server["state"] = "ready"): Server => ({ key, id: key || "me", name, state, lastSeen: null, machine: undefined });
const mac = server("", "This Mac");
const names: Names = {
  agents: [
    { id: "open", name: "OpenCode", models: [{ value: "a/flash", name: "DeepSeek V4.1 Flash" }, { value: "a/pro", name: "DeepSeek V4 Pro" }] },
    { id: "codex", name: "Codex", models: [] },
  ],
  servers: [{ machine: "me", name: "", agents: false }, { machine: "b2", name: "mini", agents: true }, { machine: "c3", name: "homelab", agents: false }],
  there: new Map([["b2", [{ id: "codex", name: "Codex", models: [{ value: "g", name: "Mac\u202etest" }] }]]]),
};

describe("models, agents and servers", () => {
  const items = nameItems(names, mac, [mac, server("b2", "mac-mini", "reconnecting")]);
  const found = (query: string) => matchNames(items, query).map(({ name, more, away }) => `${name}: ${more}${away ? " (away)" : ""}`);

  it("are found by the start of a word, as the mockup 10 shows", () => {
    expect(found("deep")).toEqual(["DeepSeek V4.1 Flash: OpenCode on This Mac", "DeepSeek V4 Pro: OpenCode on This Mac"]);
    expect(found("deepseekv4.1")).toEqual(["DeepSeek V4.1 Flash: OpenCode on This Mac"]);
    expect(found("flash")).toEqual(["DeepSeek V4.1 Flash: OpenCode on This Mac"]);
    expect(found("mac")).toEqual(["mac-mini: Server, reconnecting (away)", "Mac<U+202E>test: Codex on mac-mini (away)", "This Mac: Server, ready"]);
    expect(found("codex")).toEqual(["Codex: Agent on This Mac", "Codex: Agent on mac-mini (away)"]);
    expect(found("home")).toEqual(["homelab: Server, read only"]);
    expect(found("eep")).toEqual([]);
  });

  it("say in the field on which other server an agent is", () => {
    expect(matchNames(items, "codex").map(({ words }) => words)).toEqual([undefined, "Codex on mac-mini"]);
    const same = nameItems({ ...names, agents: [] }, mac, [mac, server("b2", "This Mac"), server("c3", "This Mac (b2)")]);
    expect(same.filter(({ target }) => !target.agent).map(({ name }) => name)).toEqual(["This Mac", "This Mac (b2)", "This Mac (b2) (c3)"]);
  });

  it("stay away while nothing is typed, and models also with one letter", () => {
    expect(found("")).toEqual([]);
    expect(found("d")).toEqual([]);
    expect(found("o")).toEqual(["OpenCode: Agent on This Mac"]);
  });

  it("need a second server before there are servers to choose", () => {
    expect(nameItems({ agents: [], servers: names.servers.slice(0, 1), there: new Map() }, mac, [mac])).toEqual([]);
    expect(nameItems(undefined, mac, [mac])).toEqual([]);
  });

  it("say that a server gave no answer when the app doesn't know it", () => {
    const gone = nameItems({ ...names, agents: [], servers: names.servers.slice(0, 2), there: new Map([["b2", null]]) }, mac, [mac]);
    expect(gone.at(-1)).toMatchObject({ name: "mini", more: "Server, no answer", away: true });
  });
});

describe("the message for a field", () => {
  const chosen = new Map<string, Chosen>([
    ["\u00a0orders.ts", { path: "src/orders.ts" }], ["\u00a0my notes.md", { path: "docs/my notes.md" }],
    ["\u00a0DeepSeek V4.1 Flash", { target: { agent: "open", model: "a/flash" } }], ["\u00a0mac-mini", { target: { server: "b2" } }],
  ]);
  const text = "Ask @DeepSeek V4.1 Flash on @mac-mini. See @orders.ts, @my notes.md and @orders.ts".replaceAll("@", "@\u00a0").replace(/\u00a0(?=orders\.ts$)/, "");
  const sent = {
    text: 'Ask @DeepSeek V4.1 Flash on @mac-mini. See @src/orders.ts, @"docs/my notes.md" and @orders.ts',
    files: ["src/orders.ts", "docs/my notes.md"],
    named: [{ text: "DeepSeek V4.1 Flash", agent: "open", model: "a/flash" }, { text: "mac-mini", server: "b2" }],
  };

  it("has whole paths, and says who was chosen", () => {
    expect(toSend(text, chosen)).toEqual(sent);
    expect(toSend("nobody @here", chosen)).toEqual({ text: "nobody @here", files: [], named: [] });
  });

  it("comes back as it was", () => {
    const back = toField(sent, new Map());
    expect(back.text).toBe(text);
    expect(toSend(back.text, back.chosen)).toEqual(sent);
    expect(chipsIn(back.text, back.chosen)).toHaveLength(4);
  });

  it("never lets a name stand for something else", () => {
    const back = toField(sent, new Map<string, Chosen>([["\u00a0mac-mini", { path: "mac-mini" }], ["\u00a0orders.ts", { path: "test/orders.ts" }]]));
    expect(back.text).toContain("on @\u00a0mac-mini (2). See @\u00a0src/orders.ts,");
    expect(toSend(back.text, back.chosen)).toMatchObject({ files: sent.files, named: [sent.named[0], { text: "mac-mini (2)", server: "b2" }] });
  });
});
