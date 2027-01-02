import type { About, Server, Session } from "@ade/client";
import { describe, expect, it } from "vitest";
import { addressProblem, addressWords, awayStatus, awayWords, countSessions, countWords, facts, menuWords, seenWords, span, timeLeft } from "../src/server-words.ts";

const MINUTE = 60_000;
const NOW = 100 * 1_440 * MINUTE;
const server = (part: Partial<Server> = {}): Server => ({ key: "3fa9", id: "3fa9", name: "hetzner-1", state: "ready", lastSeen: null, machine: undefined, ...part });
const session = (status: Session["status"], settled = false) => ({ status, settled }) as Session;

describe("the words about a server", () => {
  it("say for a session only what is sure", () => {
    const words = (part: Partial<Server>) => awayStatus(server(part), NOW);
    expect([words({}), words({ state: "connecting" }), words({ state: "reconnecting" }), words({ state: "refused" })]).toEqual([undefined, undefined, "Reconnecting", "No access"]);
    expect([null, NOW - 120 * MINUTE, NOW].map((lastSeen) => words({ state: "offline", lastSeen }))).toEqual(["Offline", "Last seen 2h", "Last seen now"]);
    expect(awayStatus(undefined, NOW)).toBeUndefined();
  });
  it("say why nothing can be sent", () => {
    expect([awayWords(undefined), awayWords(server({ state: "offline" })), awayWords(server({ state: "refused", name: "mac\u202Emini" }))]).toEqual(["Reconnecting", "hetzner-1 is offline", "mac<U+202E>mini doesn't let this app in"]);
  });
  it("say how long", () => {
    expect([0, 1, 59, 60, 1_439, 1_440, 2_879, 2_880].map((minutes) => span(NOW - minutes * MINUTE, NOW))).toEqual(["under 1 min", "1 min", "59 min", "1 hour", "23 hours", "24 hours", "47 hours", "2 days"]);
    expect([seenWords(null, NOW), seenWords(NOW, NOW), seenWords(NOW - 120 * MINUTE, NOW)]).toEqual(["Never reached", "Last seen now", "Last seen 2 hours ago"]);
    expect([timeLeft(NOW + 65_000, NOW), timeLeft(NOW + 1, NOW), timeLeft(NOW, NOW)]).toEqual(["1:05", "0:01", undefined]);
  });
  it("count what runs and waits", () => {
    const counts = countSessions([session("running"), session("running"), session("needs_you"), session("done"), session("needs_you", true)]);
    expect([countWords(counts, false), countWords(counts, true), countWords({ running: 0, waiting: 0 }, false)]).toEqual(["2 running, 1 waiting for you", "2 were running, 1 was waiting for you", "Nothing runs"]);
  });
  it("take only addresses that the server takes", () => {
    expect(["http://mac-mini:41830", "http://127.0.0.1:1"].map(addressProblem)).toEqual([undefined, undefined]);
    for (const wrong of ["", "mac-mini:41830", "https://mac-mini:41830", "http://mac-mini", "http://mac-mini:0", "http://mac-mini:70000", "http://me@mac-mini:1", "http://mac-mini:1/x", "http://a b:1"]) expect(addressProblem(wrong), wrong).toBeDefined();
    expect([addressWords(undefined), addressWords("http://mac-mini:41830")]).toEqual(["No address yet", "mac-mini:41830"]);
  });
  it("say what a computer is, and how busy", () => {
    const gib = 1_073_741_824;
    const about: About = { system: "Ubuntu 24.04, x64", version: "0.1.0", upSince: NOW - 2_880 * MINUTE, cpu: { used: 0.41, cores: 8 }, memory: { used: 9.2 * gib, total: 16 * gib }, disk: { free: 61e9, total: 80e9 }, tookMs: 1 };
    expect(facts(about, 38.2, NOW).map(([, value]) => value)).toEqual(["38 ms", "Ubuntu 24.04, x64", "41% of 8 cores", "9.2 of 16 GB", "61 GB free", "0.1.0, up 2 days"]);
    const words = (part: Partial<Server>, look?: About) => menuWords(server(part), [session("running"), session("done"), session("done", true)], look, NOW);
    expect([words({}, about), words({}), menuWords(server(), [], undefined, NOW), words({ state: "connecting" })]).toEqual(["2 sessions, 6.8 GB memory free", "2 sessions", "No open sessions", ""]);
    expect([words({ state: "offline", lastSeen: NOW - 120 * MINUTE }), words({ state: "reconnecting", lastSeen: NOW - 2 * MINUTE }), words({ state: "reconnecting" }), words({ state: "refused" })]).toEqual(["Last seen 2 hours ago", "Link lost 2 min ago", "Link lost", "It doesn't let this app in"]);
    expect(facts(undefined, undefined, NOW).every(([, value]) => value === "…")).toBe(true);
  });
});
