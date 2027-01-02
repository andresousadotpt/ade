import type { CommandRow, SecretRow, Variable, OnServer, Stage } from "@ade/client";
import { leftWords, taskWords } from "../src/task-words.ts";
import { describe, expect, it } from "vitest";
import { readEnv, startsPlain } from "../src/env-file.ts";
import rust from "../../../crates/ade-daemon/src/environment.rs?raw";
import { allProjects, commandWords, doubts, list, nameProblem, placeWords, projectNames, RESERVED, RESERVED_STARTS, sameAs, secretWords, usableBy, valueProblem, whenWords } from "../src/variables.ts";

/** Names with their values. */
const values = (text: string) => Object.fromEntries(readEnv(text).entries.map(({ name, value }) => [name, value]));

describe("reading a .env file", () => {
  it("reads lines with and without quotes, export and comments", () => {
    expect(values(`# a comment
PLAIN=one
export  EXPORTED = two words   # a comment
  INDENTED="a # in quotes" # and one after
SINGLE='it stays \\n "as" $it $(is)'
BACK=\`it's "both"\`
EMPTY=
ONLY_COMMENT= # nothing
#NOT=there

URL=postgres://user:pa=ss#word@localhost:5432/app?a=b&c=d==
COLOUR=#ffffff
`)).toEqual({
      PLAIN: "one", EXPORTED: "two words", INDENTED: "a # in quotes", SINGLE: 'it stays \\n "as" $it $(is)', BACK: `it's "both"`, EMPTY: "", ONLY_COMMENT: "",
      URL: "postgres://user:pa=ss#word@localhost:5432/app?a=b&c=d==", COLOUR: "#ffffff",
    });
  });

  it("reads several lines in quotes, and knows which line comes next", () => {
    const { entries, unread } = readEnv(`KEY="-----BEGIN-----\nabc=\n-----END-----"\nnonsense\nNEXT='a\nb'\nLAST=1`);
    expect(entries.map(({ name, value, line }) => [name, value, line])).toEqual([["KEY", "-----BEGIN-----\nabc=\n-----END-----", 1], ["NEXT", "a\nb", 5], ["LAST", "1", 7]]);
    expect(unread).toEqual([4]);
    expect(values('A="one\\ntwo\\t\\"three\\" \\\\ \\d \\$x"')).toEqual({ A: 'one\ntwo\t"three" \\ \\d $x' });
  });

  it("takes files from Windows, and a mark at the start", () => {
    expect(values('\uFEFFA=one\r\nB="two\r\nlines"\r\nC=three \r\n')).toEqual({ A: "one", B: "two\nlines", C: "three" });
  });

  it("never fills in a name, and says where another program would", () => {
    const { entries } = readEnv('A=$HOME/x\nB="${A}b"\nC=\'$A\'\nD=cost$\nE="$(whoami)"');
    expect(entries.map(({ value, refers }) => [value, refers])).toEqual([["$HOME/x", true], ["${A}b", true], ["$A", false], ["cost$", false], ["$(whoami)", true]]);
  });

  it("counts only the last one of the same name", () => {
    expect(readEnv("A=1\nB=2\nA=3").entries.map(({ name, value, line, again }) => [name, value, line, again])).toEqual([["B", "2", 2, false], ["A", "3", 3, true]]);
  });

  it("says which lines it did not understand, and goes on after them", () => {
    const { entries, unread } = readEnv('A="never closed\nB=2\nexport C\nD="x"y\n=5\nE=5');
    expect([entries.map(({ name }) => name), unread]).toEqual([["B", "E"], [1, 3, 4, 5]]);
    expect(readEnv("")).toEqual({ entries: [], unread: [] });
  });

  it("never takes a piece of a key for a name", () => {
    const key = "-----BEGIN MADE UP KEY-----\nbm90IGEga2V5\nc28gaXQgaXMgZmluZQ=\nabcdef==\nX=1\n-----END MADE UP KEY-----";
    const names = (text: string) => { const { entries, unread } = readEnv(text); return [entries.map(({ name }) => name), unread]; };
    expect(names(`A=1\nKEY=${key}\nB=2`)).toEqual([["A", "B"], [2, 3, 4, 5, 6, 7]]);
    expect(names(`${key}\nB=2`)).toEqual([["B"], [1, 2, 3, 4, 5, 6]]);
    expect(names(`KEY="${key}\nB=2`)).toEqual([["B"], [1, 2, 3, 4, 5, 6]]);
    expect(names("KEY=-----BEGIN MADE UP KEY-----\nabc=\nB=2")).toEqual([[], [1, 2, 3]]);
    expect(names(`KEY="${key}"\nB=2`)).toEqual([["KEY", "B"], []]);
    expect(names(`KEY=${key.replaceAll("\n", "\\n")}\nB=2`)).toEqual([["KEY", "B"], []]);
    // Without the first line, only the end gives it away.
    expect(names("c28gaXQgaXMgZmluZQ=\nabcdef==\nbm90IGEga2V5IGF0IGFsbA=\nB=1\nmyName=\nA1=\nEMPTY=")).toEqual([["B", "myName", "A1", "EMPTY"], [1, 2, 3]]);
    expect(names("KEY=c28gaXQgaXMgZm\nluZSBhbmQgc28gb\nzGc=\nB=1")).toEqual([["KEY", "B"], [2, 3]]);
  });

  it("starts with a secret, except for a few harmless names", () => {
    expect(["PORT", "node_env", "LOG_LEVEL", "DATABASE_URL", "PORT_KEY", "DEBUG"].map(startsPlain)).toEqual([true, true, true, false, false, false]);
  });
});

describe("before saving", () => {
  it("refuses the same names as the server", () => {
    const listOf = (name: string) => [...rust.split(`const ${name}: &[&str] = &[`)[1]!.split("];")[0]!.matchAll(/"([^"]+)"/g)].map(([, one]) => one);
    expect([...RESERVED]).toEqual([...listOf("REFUSED"), ...listOf("PROXIES")]);
    expect(RESERVED_STARTS).toEqual(listOf("REFUSED_STARTS"));
  });

  it("refuses names that no variable may have", () => {
    for (const good of ["DATABASE_URL", "_x", "a1", "x".repeat(100), "HOMEPAGE", "PATHS", "GITHUB_TOKEN"]) expect(nameProblem(good)).toBeUndefined();
    for (const bad of ["", "1A", "A-B", "A B", "É", "x".repeat(101), "path", "Ld_Preload", "DYLD_X", "GIT_DIR", "PYTHONPATH", "npm_config_registry", "ADE_TOKEN", "XDG_CONFIG_HOME", "logname", "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS", "https_proxy", "NODE_OPTIONS"]) expect(nameProblem(bad), bad).toBeTypeOf("string");
  });
  it("knows the limits of a value", () => {
    expect([valueProblem(""), valueProblem("a\0b"), valueProblem("é".repeat(16_385))].every((problem) => problem !== undefined)).toBe(true);
    expect([valueProblem(" "), valueProblem("a\nb"), valueProblem("é".repeat(16_384))]).toEqual([undefined, undefined, undefined]);
  });
  it("doubts live keys, spaces at the ends, and short secrets", () => {
    const ids = (value: string, kind: Variable["kind"] = "secret") => doubts(value, kind).map(({ id }) => id);
    expect([ids("sk_live_made_up"), ids("rk_live_made_up", "plain"), ids("sk_test_made_up")]).toEqual([["live"], ["live"], []]);
    expect([ids("long enough "), ids("\nlong enough"), ids("long enough")]).toEqual([["space"], ["space"], []]);
    expect([ids("1234567"), ids("12345678"), ids("1234567", "plain"), ids(" sk_live")]).toEqual([["short"], [], [], ["space"]]);
    // A doubt never repeats the value.
    expect(JSON.stringify(doubts(" sk_live_hush", "secret"))).not.toContain("hush");
  });
});

const variable = (part: Partial<Variable>): Variable => ({ id: "v", name: "A", kind: "secret", project: null, environment: null, value: null, createdAt: 0, updatedAt: 0, usedAt: null, unseen: false, ...part });
describe("where a variable counts", () => {
  const [one, two] = [{ key: "/home/me/work/api", name: "api" }, { key: "/srv/api", name: "api" }];
  const all = [variable({ id: "all" }), variable({ id: "one", project: one!, environment: "staging" }), variable({ id: "two", project: two! })];
  it("says it in words", () => {
    expect([placeWords("acme-api", "development"), placeWords("acme\u202E", null), placeWords(null, "staging"), placeWords(null, null)]).toEqual(["acme-api, development", "acme<U+202E>", "all projects, staging", "all projects"]);
    expect([...projectNames([one!, two!, { key: "/x", name: "shop" }]).values()]).toEqual(["api (~/work/api)", "api (/srv/api)", "shop"]);
  });
  it("finds the same one, and what a project can use", () => {
    expect([sameAs(all, "A", null, null)?.id, sameAs(all, "A", one!.key, null), sameAs(all, "A", one!.key, "staging")?.id]).toEqual(["all", undefined, "one"]);
    expect([usableBy(all, undefined), usableBy(all, one!.key)].map((some) => some.map(({ id }) => id))).toEqual([["all", "one", "two"], ["all", "one"]]);
    expect(allProjects([two!], all)).toEqual([two, one]);
  });
});

describe("lines in the chat", () => {
  const base = { id: "r", index: 0, firstSeq: 1, lastSeq: 1, ts: 0 };
  const secret = (part: Partial<SecretRow>): SecretRow => ({ ...base, type: "secret", name: "DATABASE_URL", reason: "", usedFor: null, environment: "development", project: "acme-api", state: "waiting", savedFor: null, ...part });
  const command = (part: Partial<CommandRow>): CommandRow => ({ ...base, type: "command", command: "pnpm db:migrate", names: ["A", "B", "C"], environment: "development", folder: "", state: "done", exitCode: 0, ms: 4_100, hidden: 1, ...part });
  it("say what happened to a value", () => {
    expect(secretWords(secret({ state: "saved", savedFor: { allProjects: false, environment: "development" } }))).toBe("You added DATABASE_URL for acme-api, development");
    expect(secretWords(secret({ state: "saved", savedFor: { allProjects: true, environment: null } }))).toBe("You added DATABASE_URL for all projects");
    expect((["waiting", "session", "declined", "cancelled"] as const).map((state) => secretWords(secret({ state })))).toEqual(["Waiting for a value", "You gave DATABASE_URL only for this session", "You declined DATABASE_URL", "The request for DATABASE_URL was cancelled"]);
  });
  it("say how a command ended", () => {
    expect(commandWords(command({}))).toEqual({ before: "Ran", after: "with A, B and C", end: "exit 0, 4.1 s, 1 value hidden", failed: false });
    expect(commandWords(command({ exitCode: 1, hidden: 3, ms: 125_000 }))).toMatchObject({ end: "exit 1, 2 min, values hidden 3 times", failed: true });
    expect(commandWords(command({ exitCode: null, hidden: 0 }))).toMatchObject({ end: "ended early, 4.1 s", failed: true });
    expect([commandWords(command({ state: "refused" })).before, commandWords(command({ state: "cancelled", ms: null })).before, commandWords(command({ state: "cancelled" })).before]).toEqual(["You didn't allow", "Cancelled", "Stopped"]);
    expect([list([]), list(["A"]), list(["A", "B"])]).toEqual(["", "A", "A and B"]);
  });
  it("say what another server did here", () => {
    const own = { names: [], hidden: 0 };
    expect(commandWords(command(own))).toMatchObject({ before: "Ran", after: "" });
    expect((["waiting", "running", "refused", "done", "cancelled"] as const).map((state) => commandWords(command({ ...own, write: "a.txt", state })).before)).toEqual(["Waiting for your approval", "Writing", "You didn't allow writing", "Wrote", "Stopped"]);
    expect(commandWords(command({ ...own, problem: "The link was taken back" }))).toMatchObject({ before: "Could not run", failed: true });
  });
  it("say what happens on another server", () => {
    const server = (stage: Stage): OnServer => ({ machine: "m", name: "mac-mini", stage, session: null });
    const code = { commit: "abc", uncommitted: 1, leftOut: [".env"], more: 0 };
    const title = (stage: Stage, part: Partial<CommandRow>) => taskWords(command({ names: [], hidden: 0, ...part }), server(stage)).title;
    expect((["sends", "prepares", "waits", "runs"] as const).map((stage) => title(stage, { state: "running" }))).toEqual(["Working on mac-mini", "Working on mac-mini", "Waits for your yes on mac-mini", "Working on mac-mini"]);
    expect([title("runs", {}), title("runs", { exitCode: 2 }), title("waits", { state: "refused" }), title("runs", { state: "cancelled" }), title("runs", { write: "a.txt" })]).toEqual(["Ran on mac-mini", "Ran on mac-mini, with an error", "Not allowed on mac-mini", "Stopped on mac-mini", "Wrote a file on mac-mini"]);
    // What nobody could check is no failed test.
    const lost = taskWords(command({ names: [], state: "cancelled", ms: null, exitCode: null, code, problem: "Could not check how it ended. mac-mini: no answer" }), server("runs"));
    expect([lost.title, lost.steps.some(({ tone }) => tone === "failed")]).toEqual(["Could not check on mac-mini", false]);
    expect(taskWords(command({ names: [], code }), server("runs")).steps.map(({ side }) => side)).toEqual(["1 file not committed yet", "exit 0, 4.1 s, 1 value hidden"]);
    expect([leftWords(code), leftWords({ ...code, leftOut: [".env", "a.pem"], more: 3 })]).toEqual(["Stayed here: .env", "Stayed here: .env, a.pem and 3 more"]);
  });
  it("say for a check how it ended, and only what its exit code proves", () => {
    const server: OnServer = { machine: "m", name: "mac-mini", stage: "runs", session: null };
    const words = (part: Partial<CommandRow>) => {
      const { title, steps } = taskWords(command({ names: [], hidden: 0, command: "pnpm test", ...part }), server);
      return [title, steps.at(-1)!.words, steps.at(-1)!.tone];
    };
    const check = { kinds: ["tests" as const], passes: true, fails: true };
    expect(words({ check })).toEqual(["Checked on mac-mini", "Tests passed", "good"]);
    expect(words({ check, exitCode: 1 })).toEqual(["Checked on mac-mini: 1 problem", "Tests failed", "failed"]);
    expect(words({ check: { ...check, kinds: ["types", "build"] } })[1]).toBe("Type check and build passed");
    expect(words({ check: { ...check, passes: false } })).toEqual(["Ran on mac-mini", "Ran", "good"]);
    expect(words({ check: { ...check, fails: false }, exitCode: 1 })).toEqual(["Ran on mac-mini, with an error", "Ran", "failed"]);
    expect(words({ check, exitCode: null })[0]).toBe("Ran on mac-mini, with an error");
    expect(words({ check, state: "running" })[0]).toBe("Checking on mac-mini");
    // Another server can send anything.
    for (const wrong of [{}, { kinds: "tests" }, { kinds: ["constructor"], passes: true }, null]) expect(words({ check: wrong as never })[1]).toBe("Ran");
  });
  it("say when", () => {
    const now = new Date(2027, 0, 3, 15, 0).getTime();
    expect([now - 5_000, now - 240_000, new Date(2027, 0, 3, 9, 2).getTime(), new Date(2027, 0, 1, 14, 2).getTime()].map((at) => whenWords(at, now))).toEqual(["just now", "4 min ago", "today at 09:02", "1 Jan at 14:02"]);
  });
});
