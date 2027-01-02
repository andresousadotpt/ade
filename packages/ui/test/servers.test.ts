import type { About, Row, Server, Session, Tailnet } from "@ade/client";
import { describe, expect, it } from "vitest";
import { allWants, addressProblem, addressWords, awayStatus, awayWords, countSessions, countWords, facts, forwardCommand, inTailnet, isDirect, menuWords, pathWords, usedWords, viaTailscale, wantWords, wayWords, seenWords, span, timeLeft } from "../src/server-words.ts";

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
  const at = (...addresses: string[]) => server({ machine: { id: "3fa9", name: "hetzner-1", addresses } as Server["machine"] });
  it("say how a server is reached, and only what is known", () => {
    const addresses = ["http://hetzner-1.example.ts.net:41830", "http://100.64.0.1:41830", "http://100.127.3.4:1", "http://hetzner-1:41830", "http://100.128.0.1:1", "http://10.0.0.1:1", "http://x.ts.net.example.com:1"];
    expect(addresses.map(viaTailscale)).toEqual([true, true, true, false, false, false, false]);
    expect([...addresses.slice(0, 4).map((one) => at(one)), at()].map(wayWords)).toEqual(["hetzner-1, via Tailscale", "100.64.0.1, via Tailscale", "100.127.3.4, via Tailscale", "hetzner-1:41830", "No address yet"]);
    const tailnet = (direct?: boolean | null): Tailnet => ({ state: "ready", machines: [{ name: "hetzner-1", address: "hetzner-1.example.ts.net", system: "Linux", online: true, ...(direct === undefined ? {} : { direct }) }] });
    expect([true, false, null, undefined].map((direct) => isDirect(at(addresses[0]!), tailnet(direct)))).toEqual([true, false, undefined, undefined]);
    expect([isDirect(at(addresses[3]!), tailnet(true)), isDirect(at(), tailnet(true)), inTailnet(addresses[0], undefined)]).toEqual([undefined, undefined, undefined]);
    // Several addresses say nothing, until one of them has answered.
    const both = at(addresses[0]!, addresses[3]!);
    expect([wayWords(both), isDirect(both, tailnet(true))]).toEqual(["hetzner-1.example.ts.net:41830", undefined]);
    expect([wayWords({ ...both, address: addresses[0]! }), isDirect({ ...both, address: addresses[0]! }, tailnet(true))]).toEqual(["hetzner-1, via Tailscale", true]);
    expect([wayWords({ ...both, address: addresses[3]! }), isDirect({ ...both, address: addresses[3]! }, tailnet(true))]).toEqual(["hetzner-1:41830", undefined]);
    expect([pathWords(true, 38.2), pathWords(false, 90), pathWords(undefined, 38), pathWords(undefined, 0.2), pathWords(true, 0.2)]).toEqual(["Direct, 38 ms", "Through a relay, 90 ms", "38 ms", "Under 1 ms", "Direct, under 1 ms"]);
  });
  it("make a command that opens a port of it here", () => {
    const { machine } = at("http://hetzner-1.example.ts.net:41830");
    const command = (host: string | null) => forwardCommand(server({ machine: { ...machine!, host } }), 3000);
    expect([null, "ade@hetzner-1", "ssh -p 2222 ade@hetzner-1", "ssh -J a,b -i ~/.ssh/work ade@[2001:db8::1]", "x; rm -rf ~", "$(x)"].map(command)).toEqual([
      "ssh -N -L 3000:127.0.0.1:3000 hetzner-1.example.ts.net", "ssh -N -L 3000:127.0.0.1:3000 ade@hetzner-1", "ssh -N -L 3000:127.0.0.1:3000 -p 2222 ade@hetzner-1",
      "ssh -N -L 3000:127.0.0.1:3000 -J a,b -i '~/.ssh/work' 'ade@[2001:db8::1]'", undefined, undefined,
    ]);
    // Nobody knows where ssh goes then.
    for (const address of ["http://127.0.0.1:41830", "http://localhost:41830", "http://-Fconfig:41830"]) expect(forwardCommand(at(address), 3000), address).toBeUndefined();
  });
  it("say what an agent wants, in one line", () => {
    const ask = (title: string, detail = "") => wantWords({ type: "ask", title, detail } as Row);
    expect([ask("Run a command", "pnpm db:migrate"), ask("Change .env.production", "+1"), ask("Delete the branch"), ask("Run a command"), ask("Run a command in sub", "ls")]).toEqual(["wants to run pnpm db:migrate", "wants to change .env.production", "wants your approval: Delete the branch", "wants your approval: Run a command", "wants your approval: Run a command in sub"]);
    // What is left out has a mark, and what can't be seen is made visible.
    expect([ask("Run a command", "ls\nrm -rf x"), ask("Run a command", "ls \u202Ex"), ask("Run a command", `echo ${"a".repeat(200)}`)?.length]).toEqual(["wants to run ls …", "wants to run ls <U+202E>x", "wants to run ".length + 91]);
    expect([wantWords({ type: "question", message: "Which port?" } as Row), wantWords(undefined), wantWords({ type: "text" } as Row), wantWords({ type: "ask" } as Row), wantWords({ type: "question", message: 1 } as never)]).toEqual(["asks: Which port?", undefined, undefined, undefined, undefined]);
  });
  it("say that more than one thing waits", () => {
    const ask = (detail: string) => ({ type: "ask", title: "Run a command", detail }) as Row;
    expect([allWants(undefined), allWants([]), allWants([ask("ls")]), allWants([ask("ls"), ask("rm -rf x"), ask("x")])]).toEqual([undefined, undefined, "wants to run ls", "wants to run ls, and 2 more"]);
  });
  it("say what an agent uses", () => {
    const mib = 1_048_576;
    expect([1, 620 * mib, 1_126 * mib, 20_480 * mib].map(usedWords)).toEqual(["1 MB memory", "620 MB memory", "1.1 GB memory", "20 GB memory"]);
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
