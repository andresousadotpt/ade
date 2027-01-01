import type { TerminalRun, TerminalRuns } from "@ade/client";
import { describe, expect, it, vi } from "vitest";
import { WaitingRuns } from "../src/terminal-runs.ts";

const run = (id: string): TerminalRun => ({ id, at: 1, command: "pnpm test", folder: "/work", project: "work", environment: "development", names: ["KEY"] });
/** A server that answers when the test says so. */
function server() {
  const answers: ((runs: TerminalRun[]) => void)[] = [];
  const one = {
    connected: true,
    isConnected: () => one.connected,
    runs: () => new Promise<TerminalRuns>((done) => void answers.push((runs) => done({ runs, allowed: [] }))),
    answers,
  };
  return one;
}

function setup() {
  const all = new Map([["", server()], ["b", server()]]);
  const changed = vi.fn<(news: boolean) => void>();
  const waiting = new WaitingRuns({ servers: () => [...all.keys()].map((key) => ({ key })), server: (key) => all.get(key) }, changed);
  const shown = () => waiting.all().map(({ server, id }) => `${server}:${id}`);
  const until = (list: string[]) => vi.waitFor(() => expect(shown()).toEqual(list));
  return { all, changed, waiting, shown, until };
}

describe("commands from a terminal", () => {
  it("shows one from here while another server never answers", async () => {
    const { all, changed, waiting, until } = setup();
    waiting.load();
    all.get("")!.answers[0]!([run("1")]);
    await until([":1"]);
    expect(changed.mock.calls).toEqual([[true]]);
    // The other one comes later. The same id is another command there.
    all.get("b")!.answers[0]!([run("1")]);
    await until([":1", "b:1"]);
  });

  it("only counts the last answer of each server", async () => {
    const { all, waiting, until } = setup();
    waiting.load();
    void waiting.ask("");
    const [old, last] = all.get("")!.answers;
    last!([run("2")]);
    await until([":2"]);
    old!([run("1"), run("2")]);
    all.get("b")!.answers[0]!([run("3")]);
    await until([":2", "b:3"]);
  });

  it("takes away the question of a server that is away or gone, and keeps the one from here", async () => {
    const { all, changed, waiting, shown, until } = setup();
    waiting.load();
    for (const { answers } of all.values()) answers[0]!([run("1")]);
    await until([":1", "b:1"]);
    for (const one of all.values()) one.connected = false;
    waiting.load();
    expect(shown()).toEqual([":1"]);
    expect(changed).toHaveBeenLastCalledWith(false);
    all.get("b")!.connected = true;
    waiting.load();
    all.get("b")!.answers[1]!([run("4")]);
    await until([":1", "b:4"]);
    all.delete("b");
    waiting.load();
    expect(shown()).toEqual([":1"]);
  });
});
