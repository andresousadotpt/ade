import type { CachedRows } from "./cache.ts";
import type { AllSaid, AllWritten, Used, Cleaned, Cleanup, Processes, Tailnet, Computer, CopiesSpace, Problem, Usage, Year, Run, Schedules, About, AboutSetup, FoundSetup, SavedSetup, SetupChoices, CodeAbout, CodeAccount, CodeChecks, CodeComment, CodeDetail, CodeItem, CodeProgram, CodeProject, CodeWatch, Push, Agent, AgentCommand, AgentOption, BackupFiles, BackupState, FolderInfo, Links, ProjectCommands, ProjectFolder, PushState, Restored, RowsPage, ServerMessage, Session, Shared, AskedTool, BroughtBack, MadeAccount, MarketAgents, MarketApps, NamedAgent, NamedServer, SignInState, StartedSignIn, TerminalRun, ToolApps, Turn, Variables, WayBack, SessionResult } from "./protocol.ts";

// Another server can answer whatever it likes. What is on screen for all servers together is checked here before the
// app keeps it, so that one wrong answer never stops the rest. See docs/servers.md.

type Check = (value: unknown) => boolean;
const text: Check = (value) => typeof value === "string";
const number: Check = Number.isFinite;
const flag: Check = (value) => typeof value === "boolean";
const nullOr = (check: Check): Check => (value) => value === null || check(value);
const optional = (check: Check): Check => (value) => value === undefined || check(value);
const maybe = (check: Check): Check => optional(nullOr(check));
const listOf = (check: Check): Check => (value) => Array.isArray(value) && value.every(check);
const oneOf = (...words: string[]): Check => (value) => words.includes(value as string);
const shape = (fields: Record<string, Check>): Check => {
  const checks = Object.entries(fields);
  return (value) => typeof value === "object" && value !== null && checks.every(([name, check]) => check((value as Record<string, unknown>)[name]));
};

/** Thrown for an answer that doesn't have the shape from protocol.ts. */
export class Unreadable extends Error {
  constructor(what: string) {
    super(`The server sent ${what} that ADE can't read`);
  }
}
function checked<T>(what: string, check: Check): (value: unknown) => T {
  return (value) => {
    if (!check(value)) throw new Unreadable(what);
    return value as T;
  };
}

const codeKind = oneOf("issue", "change");
const codeRef = shape({ app: oneOf("github", "gitlab"), address: text, project: text, kind: codeKind, number });
const outside = shape({ item: nullOr(codeRef), parts: listOf(shape({ id: maybe(text), title: text, text })) });

const session = shape({
  id: text,
  title: text,
  project: text,
  agent: text,
  status: oneOf("running", "needs_you", "done"),
  lastSeq: number,
  rowCount: number,
  updatedAt: number,
  live: flag,
  statusAt: number,
  waiting: nullOr(oneOf("approval", "question", "value", "command", "proposal")),
  guarded: optional(flag),
  items: optional(listOf(codeRef)),
  settled: flag,
  branch: nullOr(text),
  worktree: flag,
  changes: nullOr(shape({ rev: number, files: number, added: number, removed: number })),
  exposed: nullOr(shape({ files: listOf(shape({ path: text, names: listOf(text) })), more: number })),
  model: nullOr(text),
  folder: nullOr(text),
  steers: flag,
  seesImages: maybe(flag),
  link: maybe(shape({ machine: text, name: text, session: text, title: text, helper: optional(flag) })),
  asker: maybe(text),
  side: optional(flag),
  setup: maybe(text),
  permission: optional(oneOf("ask", "edits")),
  apps: maybe(listOf(text)),
  schedule: maybe(shape({ id: text, name: text, over: flag, waits: flag })),
  limit: maybe(shape({ until: nullOr(number), waits: flag })),
  snoozed: maybe(shape({ until: number, since: number })),
  several: maybe(shape({ id: text, title: text, base: text, at: number })),
});
const part = shape({ used: number, total: number });

/** For lists whose parts have an id. The page would leave one of two with the same id behind. */
const distinct = (one: Check): Check => (value) => listOf(one)(value) && new Set((value as { id: string }[]).map(({ id }) => id)).size === (value as unknown[]).length;
const sessions = distinct(session);

export const readSession = checked<Session>("a session", session);
export const readSessions = checked<Session[]>("a list of sessions", sessions);
const event = shape({ seq: number, ts: number, kind: text });
const agents = distinct(shape({ id: text, name: text, icon: maybe(text), seesImages: maybe(flag), asks: optional(flag), last: optional(nullOr(shape({ how: oneOf("answered", "signed_in", "signed_out", "failed"), at: number }))) }));
const words: Check = (value) => typeof value === "object" && value !== null && !Array.isArray(value) && Object.values(value).every(text);
const setupProject = shape({ name: text, path: text, machine: text, roots: listOf(text), inside: text });
const setupApps = nullOr(listOf(shape({ id: text, app: text, account: nullOr(text), place: text })));
const plainSetup = {
  name: text, server: nullOr(shape({ machine: text, name: text })), project: setupProject, agent: shape({ id: text, name: text }),
  options: words, model: nullOr(text), worktree: flag, permission: oneOf("ask", "edits"), text, apps: setupApps, variables: listOf(text),
};
const setup = shape({ ...plainSetup, id: text, by: text, at: number });
export const readSetups = checked<SavedSetup[]>("a list of setups", distinct(setup));
export const readFoundSetup = checked<FoundSetup>("a setup", shape({
  folder: nullOr(text), agent: nullOr(text), apps: nullOr(listOf(text)), appNames: nullOr(listOf(text)), missing: listOf(shape({ what: oneOf("project", "agent", "model", "app", "variable"), words: text })),
}));
export const readAboutSetup = checked<AboutSetup>("a setup", shape({ project: setupProject, apps: setupApps, options: optional(words), text: optional(text) }));
export const readSetupChoices = checked<SetupChoices>("the choices", shape({ apps: distinct(shape({ id: text, name: text, agents: optional(nullOr(listOf(text))) })), variables: listOf(text) }));
const allowed = shape({ command: text, names: listOf(text) });
const run = shape({
  id: number, planned: number, byHand: flag, state: oneOf("working", "nothing_new", "news", "needs_you", "failed", "skipped", "missed", "refused"), ms: nullOr(number), session: nullOr(text), note: text, count: number,
  wanted: nullOr(allowed), about: maybe(text),
});
const day = (value: unknown): boolean => Number.isInteger(value) && (value as number) >= 0 && (value as number) <= 6;
const days = shape({ kind: oneOf("days"), days: listOf(day), at: text });
const hours = shape({ kind: oneOf("hours"), every: number, minute: number });
const news = shape({ kind: oneOf("news"), account: text, project: text, what: listOf(oneOf("issue", "change", "comment", "check")), everyone: flag });
const request = shape({ kind: oneOf("request") });
const when: Check = (value) => [days, hours, news, request].some((one) => one(value));
/** Someone puts it into a command, so nothing else fits in it. */
const eventAddress: Check = (value) => typeof value === "string" && /^http:\/\/127\.0\.0\.1:\d{1,5}\/events\/[\w-]{1,100}$/.test(value);
const events = shape({ lookedAt: nullOr(number), problem: nullOr(text), address: nullOr(eventAddress), hasKey: flag, waiting: number });
const schedule = shape({
  id: text, name: text, setup: shape(plainSetup), when, zone: text, missed: oneOf("skip", "once"), commands: listOf(allowed), minutes: number, dayRuns: number, dayMinutes: number,
  ends: nullOr(number), agent: nullOr(text), paused: nullOr(oneOf("you", "failures", "ended")), next: nullOr(number), last: nullOr(run), working: flag, week: shape({ runs: number, quiet: number, ms: number }), events: maybe(events),
});
export const readScheduleKey = checked<{ address: string; key: string }>("the new key", shape({ address: eventAddress, key: (value) => typeof value === "string" && /^\w{1,200}$/.test(value) }));
export const readSchedules = checked<Schedules>("the schedules", shape({ checkedAt: nullOr(number), now: number, schedules: distinct(schedule) }));
export const readRunsOf = checked<Run[]>("the history", listOf(run));
export const readNext = checked<number[]>("the next times", listOf(number));
export const readAgents = checked<Agent[]>("a list of agents", agents);
const ran = shape({ id: text, at: number, command: text, folder: text, project: text, environment: text, names: listOf(text), cautions: optional(shape({ unseen: listOf(text), short: listOf(text) })) });
export const readRuns = checked<TerminalRun[]>("a list of commands", distinct(ran));
export const readAbout = checked<About>("facts", shape({ system: text, version: text, upSince: number, cpu: shape({ used: number, cores: number }), memory: part, disk: shape({ free: number, total: number }), tookMs: number }));

/** The page keeps a height for each row up to the last one, so a false number would use up all memory. */
const MAX_INDEX = 1_000_000;
const index: Check = (value) => Number.isInteger(value) && (value as number) >= 0 && (value as number) < MAX_INDEX;
const page = shape({ rows: distinct(shape({ id: text, type: text, index, firstSeq: number, lastSeq: number, ts: number })), seq: number, back: optional(number) });
export const readPage = checked<RowsPage>("a part of a chat", page);
export const readSaved = checked<CachedRows>("a saved chat", (value) => page(value) && shape({ rowCount: index })(value) && (value as CachedRows).rows.every((row) => row.index < (value as CachedRows).rowCount));


const check = shape({ row: index, kinds: listOf(text), command: text, state: oneOf("passed", "failed", "unknown"), exitCode: nullOr(number), changedSince: flag });
const parts = shape({ start: index, end: nullOr(number), startedAt: number, endedAt: nullOr(number), steps: number, images: number, keep: listOf(index), changed: optional(flag), checks: optional(listOf(check)), small: optional(listOf(shape({ start: index, end: index, ms: number, thoughts: optional(number) }))) });
/** A turn without any row ends one before its start, which can be before the first row. */
const turn: Check = (value) => {
  if (!parts(value)) return false;
  const { start, end } = value as Turn;
  return end === null || (end >= start - 1 && index(end + 1));
};
export const readTurn = checked<Turn>("a turn", turn);
export const readResult = checked<SessionResult>("what a session has done", shape({
  task: nullOr(text), text: nullOr(text), cut: flag, problem: nullOr(text), turn: nullOr(turn), ms: number, cost: nullOr(shape({ amount: number, currency: text })),
  files: nullOr(listOf(shape({ path: text, status: oneOf("added", "changed", "deleted", "renamed"), added: number, removed: number }))), more: number,
}));
export const readLeft = checked<{ id: string; why: string }[]>("what could not be settled", listOf(shape({ id: text, why: text })));
export const readTurns = checked<Turn[]>("a list of turns", listOf(turn));

const method = shape({ id: text, name: text, description: text, type: oneOf("agent", "terminal"), command: listOf(text), env: (value) => shape({})(value) && Object.values(value as object).every(text), refused: nullOr(text) });
const SIGN_IN: Record<SignInState["step"], Check> = {
  starting: shape({}),
  choose: shape({ status: oneOf("signed_in", "signed_out", "not_needed", "unknown"), accounts: listOf(text), methods: listOf(method), canSignOut: flag, error: nullOr(text) }),
  working: shape({ methodId: text, link: nullOr(shape({ id: text, url: text, message: text })) }),
  done: shape({}),
  closed: shape({ error: nullOr(text) }),
};
const signIn: Check = (value) => shape({ step: oneOf(...Object.keys(SIGN_IN)) })(value) && SIGN_IN[(value as SignInState).step](value);

const image = shape({ id: text, type: text, width: number, height: number, bytes: number, name: text });
const comment = shape({ image: text, x: number, y: number, width: number, height: number, text });
const chosenName = shape({ text, agent: optional(text), model: optional(text), server: optional(text) });
const waiting = shape({ id: text, text, images: listOf(image), files: optional(listOf(text)), named: optional(listOf(chosenName)), comments: optional(listOf(comment)), when: oneOf("next_step", "after_turn"), from: optional(text), outside: maybe(outside) });

const option = shape({ id: text, name: text, category: oneOf("model", "thought_level"), value: text, choices: listOf(shape({ value: text, name: text, description: text, group: nullOr(text) })) });
export const readOptions = checked<AgentOption[]>("a list of choices", listOf(option));
export const readCommands = checked<AgentCommand[]>("a list of commands", listOf(shape({ name: text, description: text, hint: nullOr(text) })));
export const readOffered = checked<{ agents: NamedAgent[]; servers?: NamedServer[] }>("a list of agents", shape({
  agents: listOf(shape({ id: text, name: text, models: listOf(shape({ value: text, name: text })) })), servers: optional(listOf(shape({ machine: text, name: text, agents: flag }))),
}));
export const readFolder = checked<FolderInfo>("a folder", shape({ git: flag, branch: nullOr(text), dirty: flag, project: text, origin: maybe(text), commits: optional(flag) }));

const project = shape({ key: text, name: text });
const environment = oneOf("development", "staging");
const variable = shape({
  id: text, name: text, kind: oneOf("plain", "secret"), project: nullOr(project), environment: nullOr(environment), value: nullOr(text),
  createdAt: number, updatedAt: number, valueAt: optional(number), usedAt: nullOr(number), unseen: flag,
});
const use = shape({ at: number, sessionId: text, agent: text, command: text, names: listOf(text), exitCode: nullOr(number) });
export const readVariables = checked<Variables>("its variables", shape({ variables: distinct(variable), projects: listOf(project), broken: listOf(text), uses: listOf(use), programs: text }));

const machine = shape({ id: text, name: text, addresses: listOf(text), lastSeen: nullOr(number), lastChange: nullOr(number), missing: nullOr(number), problem: nullOr(text), control: flag, client: maybe(flag), host: maybe(text), recipient: maybe(text), behind: optional(nullOr(listOf(text))), through: optional(listOf(text)) });
const linkProjects = nullOr(distinct(shape({ id: text, name: text })));
export const readShared = checked<Shared>("its group", shape({ me: text, machines: distinct(machine), door: nullOr(number), removedBy: nullOr(text), variables: optional(listOf(shape({ id: text, machine: text, at: number }))), removed: optional(distinct(shape({ id: text, name: text, at: number }))), items: optional(listOf(shape({ item: text, by: text, at: number, others: listOf(shape({ by: text, at: number })) }))), waiting: optional(listOf(shape({ from: text, level: text, projects: linkProjects, now: shape({ level: text, projects: linkProjects }), by: text }))) }));
export const readLinks = checked<Links>("its links", shape({ links: listOf(shape({ from: text, level: text, projects: linkProjects, lastUsed: nullOr(number), commands: listOf(shape({ project: text, command: text, folder: text })) })), projects: distinct(shape({ id: text, name: text })) }));
/** What a phone hears of the group. In the place of the rest there is nothing. */
const readNames = checked<Pick<Shared, "me"> & { machines: Pick<Shared["machines"][number], "id" | "name" | "lastSeen" | "client">[] }>("its group", shape({ me: text, machines: distinct(shape({ id: text, name: text, lastSeen: nullOr(number), client: maybe(flag) })) }));
export const readGroup = (answer: unknown): Shared => {
  const { me, machines } = readNames(answer);
  return {
    me, door: null, removedBy: null,
    machines: machines.map(({ id, name, lastSeen, client }) => ({ id, name, lastSeen, client: client === true, addresses: [], lastChange: null, missing: null, problem: null, control: false })),
  };
};
export const readProcesses = checked<Processes>("its programs", shape({
  sessions: (value) => typeof value === "object" && value !== null && Object.values(value).every(number),
  ports: listOf(shape({ port: number, open: flag, program: text, session: nullOr(text), own: flag })), more: flag,
}));
export const readTailnet = checked<Tailnet>("the computers of Tailscale", shape({ state: text, machines: listOf(shape({ name: text, address: text, system: text, online: flag, ssh: optional(flag), direct: maybe(flag) })) }));
export const readAllSaid = checked<AllSaid>("what it found", shape({ finds: listOf(shape({ session: text, row: index, text })), more: flag }));
export const readAllWritten = checked<AllWritten>("your messages", shape({
  messages: listOf(shape({ row: index, text, files: optional(listOf(text)), named: optional(listOf(shape({ text, agent: optional(text), model: optional(text), server: optional(text) }))) })), more: flag,
}));
export const readWayBack = checked<WayBack>("the way back", shape({
  agent: oneOf("new", "same", "text"), last: text, why: optional(text),
  files: nullOr(shape({ now: text, changed: listOf(shape({ path: text, how: oneOf("changed", "back", "gone") })), more: number, stay: listOf(text), stayMore: number })),
}));
export const readProjects = checked<ProjectFolder[]>("its projects", listOf(shape({ path: text, name: text })));
export const readProjectCommands = checked<ProjectCommands>("the commands of a project", shape({
  project: text, path: text, problem: nullOr(text),
  commands: listOf(shape({ id: text, name: text, command: text, when: oneOf("button", "new_copy", "settle"), shared: flag, allowed: flag })),
}));
export const readPush = checked<PushState>("its notifications", shape({ key: text, on: flag }));

const count = shape({ settings: number, variables: number, others: number });
export const readBackup = checked<BackupState>("its backup", shape({
  computer: text, kit: nullOr(shape({ at: number, works: flag })), has: count, removed: flag, leftOut: number, missing: listOf(shape({ machine: text, count: number })), fileAt: nullOr(number),
  repository: nullOr(shape({ url: text, savedAt: nullOr(number), problem: nullOr(text) })),
}));
export const readBackupFiles = checked<BackupFiles>("the backups of a repository", shape({ files: listOf(shape({ name: text, data: text })), more: number }));
const some = shape({ settings: number, variables: listOf(text) });
export const readRestored = checked<Restored>("what it restored", shape({ settings: number, variables: number, kept: some, refused: some }));

const codeAbout = { login: text, name: text, rights: nullOr(listOf(text)), endsAt: nullOr(number) };
const codeAccount = shape({
  ...codeAbout, id: text, kind: oneOf("github", "gitlab"), address: text, givenName: nullOr(text), how: oneOf("token", "program"), state: oneOf("ok", "ended"),
  limitedUntil: nullOr(number), certificate: flag, addedAt: number,
});
export const readCodeAccounts = checked<CodeAccount[]>("its accounts", distinct(codeAccount));
export const readCodeAccount = checked<CodeAccount>("its accounts", codeAccount);
export const readCodeAbout = checked<CodeAbout>("an account", shape(codeAbout));
export const readCodeProgram = checked<CodeProgram>("its programs", shape({ state: oneOf("missing", "signed_out", "ready"), login: nullOr(text) }));

const codeWatch = shape({
  id: text, session: text, machine: nullOr(text), item: codeRef, account: text, everyone: flag, since: number, lookedAt: nullOr(number), toldAt: nullOr(number), others: number, problem: nullOr(text),
  ended: nullOr(oneOf("merged", "closed", "quiet", "settled", "gone", "account", "replaced", "copied")),
});
export const readCodeWatches = checked<CodeWatch[]>("the requests that it watches", distinct(codeWatch));

const person = shape({ login: text, trust: oneOf("inside", "outside", "unknown") });
const codeProject = shape({ path: text, name: text, url: text, private: flag, archived: flag, branch: nullOr(text) });
const codeItem = { kind: codeKind, project: text, number, url: text, title: text, state: oneOf("open", "closed", "merged"), draft: flag, author: person, createdAt: optional(number), updatedAt: number, labels: listOf(text), comments: nullOr(number) };
const codeChange = shape({
  from: text, to: text, commit: text, fork: flag, added: nullOr(number), removed: nullOr(number), files: nullOr(number), merge: oneOf("ready", "checking", "conflicts", "blocked", "no"),
  reason: nullOr(text), approvals: shape({ by: listOf(text), wanted: nullOr(number), changes: listOf(text) }),
});
const codeLine = shape({ kind: oneOf("same", "added", "removed"), old: nullOr(number), new: nullOr(number), text });
const codeComment = shape({ id: text, author: person, text, at: number, path: nullOr(text), line: nullOr(number), resolved: nullOr(flag), thread: text, code: optional(listOf(codeLine)) });
const next = nullOr(text);
export const readCodeProjects = checked<{ projects: CodeProject[]; next: string | null }>("a list of projects", shape({ projects: listOf(codeProject), next }));
export const readCodeProject = checked<CodeProject>("a project", codeProject);
export const readCodeItems = checked<{ items: CodeItem[]; next: string | null }>("a list of issues", shape({ items: listOf(shape(codeItem)), next }));
export const readCodeItem = checked<CodeItem>("an issue", shape(codeItem));
export const readCodeDetail = checked<CodeDetail>("an issue", shape({ ...codeItem, text, change: nullOr(codeChange) }));
export const readCodeComments = checked<{ comments: CodeComment[]; next: string | null }>("a list of comments", shape({ comments: distinct(codeComment), next }));
export const readCodeComment = checked<CodeComment>("a comment", codeComment);
export const readCodeChecks = checked<CodeChecks>("a list of checks", shape({ checks: distinct(shape({ id: text, name: text, state: oneOf("waiting", "running", "passed", "failed", "warning", "skipped"), url: nullOr(text), group: nullOr(text), took: optional(nullOr(number)), says: optional(nullOr(text)), file: optional(nullOr(text)) })), partly: flag }));
const commits = distinct(shape({ id: text, title: text }));
export const readMore = checked<Pick<Push, "commits" | "more">>("the commits", shape({ commits, more: number }));
export const readPushable = checked<Push>("its branch", shape({
  branch: nullOr(text), commit: nullOr(text), url: nullOr(text), place: nullOr(text), main: nullOr(text), commits, more: number, dirty: flag, problem: nullOr(text),
}));

const toolPlace: Check = (value) => (typeof (value as { url?: unknown } | null)?.url === "string" ? shape({ url: text }) : shape({ command: text, args: listOf(text) }))(value);
const version = shape({ title: text, about: text, readsOnly: flag, print: text, accounts: listOf(text) });
const appTool = shape({ name: text, rule: oneOf("allow", "ask", "block"), news: nullOr(oneOf("new", "changed")), versions: (value) => listOf(version)(value) && (value as unknown[]).length > 0 });
const toolAccount = shape({
  id: text, name: nullOr(text), how: oneOf("none", "fields", "browser"), fields: listOf(text), state: oneOf("ok", "ended", "rights"), wants: nullOr(text),
  tools: number, leftOut: number, lookedAt: number, usedAt: nullOr(number), addedAt: number, projects: listOf(text),
  agents: optional(nullOr(listOf(text))), usedBy: optional(nullOr(shape({ agent: text, project: text }))),
});
const named = (one: Check): Check => (value) => listOf(one)(value) && new Set((value as { name: string }[]).map(({ name }) => name)).size === (value as unknown[]).length;
const toolApp = shape({ id: text, name: text, place: toolPlace, version: text, says: text, addedAt: number, accounts: distinct(toolAccount), tools: named(appTool) });
export const readToolApps = checked<ToolApps>("its apps", shape({ apps: distinct(toolApp), projects: listOf(project), back: text }));
export const readAsked = checked<AskedTool>("this app", shape({ how: oneOf("none", "fields", "browser"), name: optional(text), version: optional(text), tools: optional(number), server: optional(text), connected: optional(text) }));
export const readMade = checked<MadeAccount>("an account", shape({ app: text, account: text }));
const started = checked<Omit<StartedSignIn, "opens">>("a sign-in", shape({ id: text, url: text, state: text, server: text }));
/** The name of the page comes from its address, and not from who sent it. */
export function readStarted(answer: unknown): StartedSignIn {
  const given = started(answer);
  const url = URL.parse(given.url);
  const isSafe = url?.protocol === "https:" || (url?.protocol === "http:" && ["127.0.0.1", "[::1]", "localhost"].includes(url.hostname));
  if (!url || !isSafe || url.username !== "" || url.password !== "") throw new Unreadable("a sign-in");
  return { ...given, url: url.href, opens: url.host };
}
export const readBrought = checked<BroughtBack>("a sign-in", (value) => shape({ error: oneOf("denied", "failed", "over") })(value) || shape({ code: text, iss: nullOr(text) })(value));

/** A page that the user can open. */
const openable = nullOr((value) => typeof value === "string" && URL.parse(value)?.protocol === "https:");
const marketProblem = nullOr(oneOf("unreachable", "busy", "strange", "fewer"));
const marketField = shape({ name: text, about: text, required: flag, secret: flag, value: nullOr(text), before: text, after: text });
const marketApp = shape({
  id: text, name: text, version: text, about: text, publisher: text, looksLike: nullOr(text), elsewhere: nullOr(text), website: openable, repository: openable,
  ways: listOf(shape({ place: toolPlace, fields: named(marketField) })), left: listOf(text), hidden: flag,
  pick: nullOr(shape({ category: text, developer: text, website: openable, privacy: openable, terms: openable, logo: text, examples: listOf(text) })),
});
export const readMarketApps = checked<MarketApps>("the apps of the marketplace", shape({ apps: distinct(marketApp), readAt: nullOr(number), problem: marketProblem }));
const values: Check = (value) => typeof value === "object" && value !== null && !Array.isArray(value) && Object.values(value).every(text);
const agentWay: Check = (value) => shape({ kind: oneOf("npm", "uv"), package: text, version: text, args: listOf(text), env: values })(value)
  || shape({ kind: oneOf("program"), url: text, sha256: nullOr(text), command: text, args: listOf(text), env: values })(value);
const marketAgent = shape({
  id: text, name: text, version: text, about: text, authors: listOf(text), license: text, website: openable, repository: openable, looksLike: nullOr(text), hidden: flag,
  icon: nullOr(text), way: nullOr(agentWay), needs: nullOr(oneOf("node", "uv")), print: nullOr(text), asks: flag, ofFile: flag, gone: flag, update: flag,
  installed: nullOr(shape({ version: text, way: agentWay, at: number, sha256: nullOr(text), skippedScripts: flag })),
  job: nullOr(shape({ stage: oneOf("waits", "downloads", "unpacks", "npm", "removes"), done: number, total: nullOr(number) })),
  failed: nullOr(shape({ code: text, words: text, expected: optional(text), got: optional(text), printed: optional(text) })),
});
const pictures: Check = (value) => values(value) && Object.values(value as Record<string, string>).every((icon) => icon.startsWith("data:image/svg+xml,"));
const marketAgents = checked<MarketAgents & { icons: Record<string, string> }>("the agents of the marketplace", shape({ agents: distinct(marketAgent), icons: pictures, others: agents, readAt: nullOr(number), problem: marketProblem, leftOut: number, canInstall: flag }));
/** Each picture comes once, and the agents have its address. */
export function readMarketAgents(answer: unknown): MarketAgents {
  const { icons, ...list } = marketAgents(answer);
  const all = new Map(Object.entries(icons));
  return { ...list, agents: list.agents.map((agent) => (agent.icon === null ? agent : { ...agent, icon: all.get(agent.icon) ?? null })) };
}
export const readFoundApps = checked<{ names: string[] }>("what it found", shape({ names: listOf(text) }));

const copy = shape({ path: text, project: text, branch: nullOr(text), bytes: nullOr(number), sessionId: nullOr(text), dirty: nullOr(flag), lost: nullOr(shape({ files: number, names: listOf(text) })) });
const copies: Check = (value) => listOf(copy)(value) && new Set((value as { path: string }[]).map(({ path }) => path)).size === (value as unknown[]).length;
export const readComputer = checked<Computer>("the separate copies", shape({ data: text, dataBytes: nullOr(number), worktrees: text, copies }));
export const readSpace = checked<CopiesSpace>("the space of the copies", shape({ count: number, bytes: nullOr(number) }));

const staying = listOf(shape({ id: text, title: text, why: text }));
export const readCleanup = checked<Cleanup>("the settled sessions", shape({ settled: number, go: listOf(shape({ id: text, title: text, copy: flag })), stay: staying }));
export const readUsed = checked<Used>("what was used", shape({ ms: number, costs: listOf(shape({ currency: text, amount: number })), reached: nullOr(text) }));
export const readCleaned = checked<Cleaned>("what it deleted", shape({ gone: listOf(text), stay: staying }));

/** A server has at most two now. */
const MOST_PROBLEMS = 10;
const diskProblem = shape({ id: text, kind: oneOf("disk"), level: oneOf("warning", "urgent"), since: number, free: number, total: number, holds: listOf(oneOf("data", "copies")) });
/** What this app can't read is left out: a newer server can know more, and a warning is no reason to lose the server. */
export const knownProblems = (all: readonly unknown[]): Problem[] =>
  (all.filter(diskProblem) as Problem[]).filter(({ id }, at, known) => known.findIndex((one) => one.id === id) === at).slice(0, MOST_PROBLEMS);

const isMessage = shape({ type: text });
/** What is in each message that ADE reads. The rest of an event is for one session only, and so an error there is, too. */
const MESSAGES = new Map<string, Check>(Object.entries({
  ready: shape({ sessions, problems: optional(Array.isArray) }),
  problems: shape({ problems: Array.isArray }),
  gone: shape({ sessionIds: listOf(text) }),
  session: shape({ session }),
  events: shape({ sessionId: text, events: listOf(event) }),
  reset: shape({ sessionId: text }),
  waiting: shape({ sessionId: text, paused: flag, messages: distinct(waiting) }),
  turn: shape({ sessionId: text, turn }),
  options: shape({ sessionId: text }),
  commands: shape({ sessionId: text }),
  sign_in: shape({ agent: text, state: signIn }),
  market: shape({ agents: flag }),
  term_runs: shape({ termId: number, command: nullOr(text) }),
  term_exit: shape({ termId: number, code: nullOr(number) }),
  error: shape({ message: text, sessionId: optional(text), agent: optional(text), termId: optional(number) }),
} satisfies Partial<Record<ServerMessage["type"], Check>>));
/** Throws for a message that is not like in protocol.ts. One with a name that is new here is for a newer app. */
export function readMessage(value: unknown): ServerMessage {
  if (!isMessage(value)) throw new Unreadable("a message");
  const message = value as ServerMessage;
  if (MESSAGES.get(message.type)?.(message) === false) throw new Unreadable(`a message (${message.type})`);
  return message;
}

const sum = { sessions: number, turns: number, ms: number, input: nullOr(number), cached: nullOr(number), output: nullOr(number), tokens: nullOr(number), costs: listOf(shape({ currency: text, amount: number })) };
export const readUsage = checked<Usage>("the usage", shape({
  since: nullOr(number),
  total: shape(sum),
  bars: listOf(shape({ at: number, total: shape(sum), agents: listOf(shape({ agent: text, ...sum })) })),
  agents: distinct(shape({ id: text, name: text, gaps: shape({ tokens: number, cost: number }), ...sum })),
  projects: distinct(shape({ id: text, name: text, ...sum })),
  sessions: listOf(shape({ id: text, title: text, agent: text, ...sum })),
  models: listOf(shape({ name: nullOr(text), chosen: flag, ...sum })),
}));
const counts = distinct(shape({ id: text, name: text, sessions: number }));
const many = (from: number, to = from): Check => (value) => listOf(number)(value) && (value as number[]).length >= from && (value as number[]).length <= to;
export const readYear = checked<Year>("the year", shape({ since: nullOr(number), days: many(365, 366), hours: many(24), months: many(12), sessions: number, ms: number, helpers: number, agents: counts, projects: counts }));
