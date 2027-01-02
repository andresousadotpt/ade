import type { Session } from "@ade/client";
import { describe, expect, it } from "vitest";
import { findThings, joinSaid, lastSessions, noteWords, NOTHING_MISSING, type Group, type Thing } from "../src/everything-words.ts";
import { commandFor } from "../src/keys.ts";

const thing = (group: Group, name: string, about = "", words = ""): Thing => ({ id: name, group, name, about, words });
const session = (id: string, statusAt: number, more: Partial<Session> = {}) => ({ id, statusAt, updatedAt: statusAt, settled: false, snoozed: null, ...more }) as Session;

describe("the field for everything", () => {
  const all = [
    thing("sessions", "Fix login redirect loop", "acme-api, hetzner-1", "session-cookies"), thing("sessions", "Obsession with tabs", "storefront, This Mac"), thing("sessions", "Sessão dos testes", "acme-api, This Mac"),
    thing("commands", "New session"), thing("commands", "Settle this session", "Fix login redirect loop"), thing("projects", "acme-api", "hetzner-1"),
    thing("pages", "Usage"), thing("settings", "When a session needs you or is done", "Notifications", "bell"),
  ];
  const names = (typed: string) => findThings(all, typed).map(({ group, things }) => [group, ...things.map(({ name }) => name)]);

  it("puts the best name first, and the group with it", () => {
    expect(names("sess")).toEqual([
      ["sessions", "Sessão dos testes", "Obsession with tabs", "Fix login redirect loop"], ["commands", "New session", "Settle this session"], ["settings", "When a session needs you or is done"],
    ]);
    expect(names("acme")).toEqual([["projects", "acme-api"], ["sessions", "Fix login redirect loop", "Sessão dos testes"]]);
    expect(names("USAGE")).toEqual([["pages", "Usage"]]);
  });
  it("needs every word, in the name or beside it", () => {
    expect(names("redirect hetz")).toEqual([["sessions", "Fix login redirect loop"]]);
    expect(names("testes sessao")).toEqual([["sessions", "Sessão dos testes"]]);
    expect(names("bell")).toEqual([["settings", "When a session needs you or is done"]]);
    expect([names("  "), names("session webhook")]).toEqual([[], []]);
  });
  it("shows at most 6 of each", () => {
    expect(findThings(Array.from({ length: 20 }, (_, i) => thing("sessions", `Task ${i}`)), "task")[0]!.things.map(({ name }) => name)).toEqual(["Task 0", "Task 1", "Task 2", "Task 3", "Task 4", "Task 5"]);
  });
  it("starts with the sessions of before", () => {
    const sessions = [session("a", 1), session("b", 5), session("open", 9), session("c", 7, { settled: true }), session("d", 6), session("e", 8, { snoozed: { until: 1, since: 1 } })];
    expect(lastSessions(sessions, "open").map(({ id }) => id)).toEqual(["d", "b", "a"]);
  });
  it("joins what was said on several servers, without sessions that it doesn't know", () => {
    const known = new Map([session("a", 1), session("m~b", 3), session("c", 2)].map((one) => [one.id, one]));
    const said = ["c", "a", "m~b", "gone"].map((session) => ({ session, row: 1, text: "x" }));
    expect(joinSaid(said, known).map(({ of }) => of.id)).toEqual(["m~b", "c", "a"]);
  });
  it("says what was not looked at", () => {
    expect([noteWords(true, true, NOTHING_MISSING), noteWords(false, true, NOTHING_MISSING), noteWords(false, false, NOTHING_MISSING)]).toEqual(["", "Searching", "Nothing found"]);
    expect(noteWords(false, false, { ...NOTHING_MISSING, away: ["homelab"] })).toBe("Nothing found. homelab is away, so only the names of its sessions were looked at");
    expect(noteWords(true, false, { away: [], old: ["homelab", "mac-mini"], failed: ["hetzner-1"], cut: ["This Mac"] })).toBe(
      "homelab and mac-mini are too old to look at what was said, so only the names of their sessions were looked at. hetzner-1 did not answer. The oldest sessions of This Mac were not looked at",
    );
  });
  it("opens with a key, also while somebody types, and leaves Ctrl+K to a shell", () => {
    const key = { code: "KeyK", altKey: false, metaKey: false, ctrlKey: true, shiftKey: false };
    const mac = { ...key, ctrlKey: false, metaKey: true };
    expect([commandFor(key, false, true), commandFor(mac, true, true, true)]).toEqual(["everything", "everything"]);
    expect([commandFor(key, false, true, true), commandFor(key, true, false), commandFor({ ...key, shiftKey: true }, false, false)]).toEqual([undefined, undefined, undefined]);
  });
});
