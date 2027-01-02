// Message types from docs/speed-test.md, docs/real-agent.md, docs/sessions.md, docs/chat.md and docs/variables.md. Later these come from the Rust types.

export type SessionStatus = "running" | "needs_you" | "done";

export type Session = {
  id: string;
  title: string;
  project: string;
  /** The id of an agent. The server may not know it any more. */
  agent: string;
  status: SessionStatus;
  lastSeq: number;
  rowCount: number;
  updatedAt: number;
  /** True when a real agent works in it, false for a made-up session. */
  live: boolean;
  /** When the status last changed. */
  statusAt: number;
  /** What a session with `needs_you` waits for. */
  waiting: "approval" | "question" | "value" | "command" | "proposal" | null;
  /**
   * It got text that other people wrote, so every yes counts once. It stays so. Missing: the server is older, and may not get
   * such a text.
   */
  guarded?: boolean;
  /** The issues and requests that it belongs to, the last one at the end. */
  items?: CodeRef[];
  /** The user decided that it needs nothing more. */
  settled: boolean;
  branch: string | null;
  /** ADE made a separate copy of the project for it. */
  worktree: boolean;
  /** Null without Git. `rev` grows when the content differs from the last look. */
  changes: { rev: number; files: number; added: number; removed: number } | null;
  /** Changed files that have the value of a secret in them, with the names of the secrets. Null when nothing was found. */
  exposed: Exposed | null;
  /** The name for people. */
  model: string | null;
  /** Where it works. Null for a made-up session. */
  folder: string | null;
  /** Its agent can read a message in the middle of a turn. */
  steers: boolean;
  /** Its agent takes images. Otherwise it gets the path of the file. Missing while the server doesn't know. */
  seesImages?: boolean | null;
  /** Agents of another server use it. Nobody here answers in it. `docs/links.md` says more. */
  link?: Linked | null;
  /** The session whose agent started this one as a helper. `docs/helpers.md` says more. */
  asker?: string | null;
  /** It only answers questions about its asker. `docs/beside-the-chat.md` says more. */
  side?: boolean;
  /** The name of the setup that it began from. `docs/setups.md` says more. */
  setup?: string | null;
  permission?: Permission;
  /** The accounts of connected apps that its agent gets. Null for all that the project may use. */
  apps?: string[] | null;
  /** The schedule that started it. `over`: its run has ended. `waits`: that was because it needs the user. */
  schedule?: { id: string; name: string; over: boolean; waits: boolean } | null;
  /** A limit ended its last turn. `until`: when that ends, in ms, if somebody said. `waits`: it goes on by itself then. */
  limit?: { until: number | null; waits: boolean } | null;
  /** Out of the way until this time, in ms, and since when. An older server doesn't say it, and can't do it. */
  snoozed?: { until: number; since: number } | null;
  /** Others got the same task at the same time. `base`: the commit that all began with. `at`: its place among them. */
  several?: Several | null;
};
export type Several = { id: string; title: string; base: string; at: number };
/** After a limit: go on when it ends, go on at once, or not by itself. */
export type AfterLimit = "wait" | "now" | "rest";
/** What may happen without asking: nothing, or also changes of files in the separate copy. */
export type Permission = "ask" | "edits";
/** `name` is what that server was called here when the session began. */
export type Linked = { machine: string; name: string; session: string; title: string; /** An agent of this server works in it, for the one there. */ helper?: boolean };

/** `more` is the number of files that were left out. */
export type Exposed = { files: { path: string; names: string[] }[]; more: number };

/** `id` is the SHA-256 of the file. The server read the rest from the file itself. The name is someone's own text. */
export type Image = {
  id: string;
  type: "image/png" | "image/jpeg" | "image/gif" | "image/webp";
  width: number;
  height: number;
  bytes: number;
  name: string;
};

/** What an agent does when a message starts with `/` and this name. All three are its own text. */
export type AgentCommand = { name: string; description: string; hint: string | null };

/** When the agent reads a message that waits. */
export type When = "next_step" | "after_turn";
/** `from` is there when ADE wrote it, to tell the agent that something has an answer. */
/**
 * What the user wrote about a place on an image of the same message. In thousandths of its width and height, from its
 * top left corner. A point has the size 0.
 */
export type ImageComment = { image: string; x: number; y: number; width: number; height: number; text: string };

/**
 * A model, an agent or a server that the user chose with `@`. `text` stands in the message after the `@`. `agent` is an
 * id and `model` a value, both of `server`. Without a server it is the one of the session, and without an agent it is the
 * server that is meant.
 */
export type Named = { text: string; agent?: string; model?: string; server?: string };
export type NamedAgent = { id: string; name: string; models: { value: string; name: string }[] };
/** `agents`: its agents can be asked for. The first one is the server of the session, without a name. */
export type NamedServer = { machine: string; name: string; agents: boolean };

export type Waiting = { id: string; text: string; images: Image[]; files?: string[]; named?: Named[]; comments?: ImageComment[]; when: When; from?: "ade" | "asker"; outside?: Outside };
export type PlanEntry = { text: string; status: "pending" | "in_progress" | "completed" };

/** An image of a session, and the index of its row. */
export type PlacedImage = { row: number; image: Image };

/** A row with a text that somebody looks for. `count` is how often what it shows has it. */
export type Found = { row: number; count: number; /** Its output has it, too. */ output?: true };
/** With `more`, the search ended before the start of the session. */
export type Finds = { finds: Found[]; more: boolean };
/** The last place in a session where the user or the agent said it. `text`: that place, on one line. */
export type Said = { session: string; row: number; text: string };
/** What the user wrote in a session, the newest first. With `more`, there is something older. */
export type AllWritten = { messages: { row: number; text: string; files?: string[]; named?: Named[] }[]; more: boolean };
/** With `more`, the search ended before the oldest session. */
export type AllSaid = { finds: Said[]; more: boolean };

/**
 * A command of a turn that was a test, a build or the like. `passed` and `failed` come from an exit code that is certainly
 * the one of the check. The same command again replaces the one before.
 */
export type Check = {
  row: number; kinds: ("tests" | "types" | "lint" | "build" | "check")[]; command: string; state: "passed" | "failed" | "unknown"; exitCode: number | null;
  /** The agent changed a file after it. */
  changedSince: boolean;
};

/** One turn of a live session, in row indexes. `end` is the last row, and null while it runs. */
export type Turn = {
  start: number;
  end: number | null;
  startedAt: number;
  endedAt: number | null;
  steps: number;
  images: number;
  /** Rows that stay visible when it is folded. */
  keep: number[];
  /** The changes of the session grew while it ran. */
  changed?: boolean;
  checks?: Check[];
  /** Small steps that one line can stand for, while the turn is not folded. `end` is the last row. */
  small?: SmallSteps[];
};
export type SmallSteps = { start: number; end: number; ms: number; /** So many of them are thoughts, and no tool calls. */ thoughts?: number };
/** The app that a tool is from: the id of the account, and how the user calls it. */
export type ToolOf = { account: string; name: string; tool: string };

export type Environment = "development" | "staging";
/** Where a variable was saved. Without an environment, it is for both. */
export type Place = { allProjects: boolean; environment: Environment | null };
export type SecretEnd = "saved" | "session" | "declined" | "cancelled";
export type CommandEnd = "done" | "refused" | "cancelled";
/** What the agent wants to run with secrets. */
export type Command = { command: string; names: string[]; environment: Environment; /** In the session's folder, and "" for that folder itself. */ folder: string; cautions?: Cautions } & CommandPlace;
/** More about a command that has to do with a link. */
export type CommandPlace = {
  /** It writes this file, and the command is the content. */
  write?: string;
  /** It is on another server. */
  server?: OnServer;
  code?: SentCode;
  /** After a yes, the same command needs no other one. */
  again?: boolean;
  /** It is a task for another agent, and the command is its text. */
  helper?: Helper;
  /** It is a check, such as the tests. `passes`: the exit code 0 says that all passed. `fails`: another one says that one failed. */
  check?: { kinds: Check["kinds"]; passes: boolean; fails: boolean };
};
/** An agent that works for the one of this session. `agent` is its id on its server. `session` is on this server; on another one it is in `server`. */
export type Helper = {
  title: string; agent: string; name: string; model: string | null; session: string | null;
  /** The commit that it began with. */
  begins: string | null;
  /** It needs the user. */
  waits: boolean;
  /** It has text of other people, so the agent that asked got nothing of it. */
  withheld: boolean;
  work: HelperWork | null;
};
/** What it did, as one commit. `names`: the first of the files. `brought`: the user brought it into the folder of this session. */
export type HelperWork = { commit: string; files: number; added: number; removed: number; names: string[]; leftOut: string[]; more: number; brought: boolean };
/** `session` is the one there. */
export type OnServer = { machine: string; name: string; stage: Stage; session: string | null };
/** The code is on its way, the other server makes its copy ready, somebody has to say yes there, or it runs. */
export type Stage = "sends" | "prepares" | "waits" | "runs";
/** `leftOut`: the first files that stayed behind, because they look like secrets. */
export type SentCode = { commit: string; uncommitted: number; leftOut: string[]; more: number };
export type ProposalEnd = "sent" | "declined" | "cancelled";
/** What the agent wrote for GitHub or GitLab. Nothing of it was sent: the user changes it and sends it, or not. */
export type Proposal = {
  what: "request" | "reply";
  /** Only of a request. */
  title: string;
  text: string;
  /** The comment that a reply is for, in the words that the agent got. */
  to: string;
  commentId: string | null;
  item: CodeRef | null;
};
/** What the agent wants a secret for. The reason and the use are its own words. */
export type SecretRequest = { name: string; reason: string; usedFor: string | null; environment: Environment; /** The name of the session's project. */ project: string };

/** One choice in a question. */
export type Pick = { value: string; title: string; description: string };
/** One thing that the agent asks. `custom` means that the user may write an own answer instead. */
export type Field = { key: string; title: string; description: string; required: boolean } & (
  | { type: "text"; default: string | null; maxLength: number | null }
  | { type: "choice"; options: Pick[]; default: string | null; custom: string | null }
  | { type: "choices"; options: Pick[]; default: string[]; min: number | null; max: number | null; custom: string | null }
  | { type: "number"; integer: boolean; default: number | null; min: number | null; max: number | null }
  | { type: "yes_no"; default: boolean | null }
);
/** Answers by the key of their field. An own answer is under the same key as the choices. */
export type Content = Record<string, string | string[] | number | boolean>;

/** `allow_session` is only in the requests of ADE itself, for the tools of an app. */
export type OptionKind = "allow_once" | "allow_session" | "allow_always" | "reject_once" | "reject_always";
/** One way to answer an approval. The name is the agent's own text, the kind is what it does. */
export type Option = { id: string; name: string; kind: OptionKind };
export type NoticeLevel = "info" | "error";
/** What the user can do about a notice. */
export type NoticeAction = "sign_in";

/** The agent makes the context of its model smaller. Sizes in tokens, when the agent said them. */
export type Compaction = { before?: number; after?: number; /** It neither worked nor failed. */ stopped?: true };

export type AdeEvent = { seq: number; ts: number } & (
  | { kind: "user"; rowId: string; text: string; images?: Image[]; files?: string[]; named?: Named[]; comments?: ImageComment[]; from?: "ade" | "asker"; outside?: Outside }
  | { kind: "text_start"; rowId: string }
  | { kind: "text_delta"; rowId: string; text: string }
  | { kind: "text_end"; rowId: string }
  | { kind: "tool_start"; rowId: string; verb: string; target: string; app?: ToolOf; compaction?: Compaction; /** What the agent thinks. Its text is the output. */ thought?: boolean }
  | { kind: "tool_update"; rowId: string; verb: string; target: string; app?: ToolOf }
  | { kind: "tool_end"; rowId: string; ok: boolean; result: string; /** When the agent said it. */ exitCode?: number; /** How long it took, without the time that it waited for the user. */ ms?: number; preview: string; outputBytes: number; images?: Image[]; compaction?: Compaction }
  /** These two make a row or change one. Without `index`, nobody could tell which while the row is not in memory. */
  | { kind: "image"; rowId: string; index?: number; image: Image }
  | { kind: "plan"; rowId: string; index?: number; entries: PlanEntry[] }
  | { kind: "ask"; rowId: string; title: string; detail: string; detailBytes: number; options: Option[]; tool?: string }
  | { kind: "ask_end"; rowId: string; answer: string | null }
  | { kind: "question"; rowId: string; message: string; fields: Field[] }
  | { kind: "question_end"; rowId: string; result: "answered" | "declined" | "cancelled"; content: Content | null }
  | { kind: "notice"; rowId: string; level: NoticeLevel; text: string; action?: NoticeAction }
  | ({ kind: "secret"; rowId: string } & SecretRequest)
  | { kind: "secret_end"; rowId: string; state: SecretEnd; savedFor: Place | null }
  | ({ kind: "command"; rowId: string; state: "waiting" | "running" } & Command)
  | { kind: "command_start"; rowId: string }
  | { kind: "helper"; rowId: string; helper: Helper }
  | { kind: "command_away"; rowId: string; stage: Stage; session: string | null; code: SentCode | null }
  | { kind: "command_end"; rowId: string; state: CommandEnd; exitCode: number | null; ms: number | null; hidden: number; problem?: string }
  /** The agent shows a page. Its HTML is the output. See docs/pages.md. */
  | { kind: "page"; rowId: string; title: string; height: number }
  | ({ kind: "proposal"; rowId: string } & Proposal)
  | { kind: "proposal_end"; rowId: string; state: ProposalEnd; url: string | null }
  | { kind: "status"; status: SessionStatus }
  /** The user went back to this message: its row and all after it are gone. */
  | { kind: "back"; rowId: string; row: number }
);

export type Row = { id: string; index: number; firstSeq: number; lastSeq: number; ts: number } & (
  | { type: "user"; text: string; images?: Image[]; files?: string[]; named?: Named[]; comments?: ImageComment[]; from?: "ade" | "asker"; outside?: Outside }
  | { type: "text"; text: string; done: boolean }
  | {
      type: "tool";
      verb: string;
      app?: ToolOf;
      exitCode?: number;
      ms?: number;
      target: string;
      state: "running" | "ok" | "failed";
      result: string;
      preview: string;
      outputBytes: number;
      images?: Image[];
      compaction?: Compaction;
      /** What the agent thinks. Its text is the output. */
      thought?: boolean;
    }
  | { type: "images"; images: Image[] }
  | { type: "plan"; entries: PlanEntry[] }
  | { type: "page"; title: string; height: number }
  | {
      type: "ask";
      title: string;
      /** The start of the command or change. All of it when it is `detailBytes` long. */
      detail: string;
      detailBytes: number;
      options: Option[];
      state: "open" | "answered" | "cancelled";
      answer: string | null;
      /** The id of the row of the tool that waits for the answer. */
      tool?: string;
    }
  | { type: "question"; message: string; fields: Field[]; state: "open" | "answered" | "declined" | "cancelled"; content: Content | null }
  | { type: "notice"; level: NoticeLevel; text: string; action?: NoticeAction }
  | ({ type: "secret"; state: "waiting" | SecretEnd; savedFor: Place | null } & SecretRequest)
  /** `hidden` is how many times a value was taken out of the output. */
  | ({ type: "command"; state: "waiting" | "running" | CommandEnd; exitCode: number | null; ms: number | null; hidden: number; /** Why it could not run to its end. */ problem?: string } & Command)
  | ({ type: "proposal"; state: "waiting" | ProposalEnd; /** Where it is now. */ url: string | null } & Proposal)
);

/** `plan` is the plan of the running turn. `open` has every secret and command that waits, also when it is older than the page. */
export type RowsPage = { session: Session; rows: Row[]; seq: number; plan?: PlanEntry[] | null; open?: Row[]; /** The last event of the kind `back`, or 0. Missing: this server can't go back. */ back?: number };
/** The same task for several models. docs/several-models.md is the contract. */
export type NewSeveral = Omit<NewChosen, "agent" | "options" | "worktree"> & { runs: ModelRun[] };
export type ModelRun = { agent: string; options: Record<string, string> };
/** What one of them has done. `ms` and `cost` are those of all turns that are over. */
export type SessionResult = {
  task: string | null; text: string | null; cut: boolean; problem: string | null; turn: Turn | null; ms: number; cost: { amount: number; currency: string } | null;
  files: { path: string; status: "added" | "changed" | "deleted" | "renamed"; added: number; removed: number }[] | null; /** So many more files. */ more: number;
};
/** What going back to a message would do. `agent`: it begins anew, knows what it knew, or gets the text of the chat. `now` is what the list is about. See docs/going-back.md. */
export type WayBack = { agent: "new" | "same" | "text"; /** The id of the last row. */ last: string; files: { now: string; changed: { path: string; how: "changed" | "back" | "gone" }[]; /** So many more change. */ more: number; /** These stay as they are. */ stay: string[]; stayMore: number } | null; /** Why the files can't go back. */ why?: string };
/** How the last use of an agent went, and when. `signed_out`: it asked for a sign-in, or said that it has none. */
export type LastUse = { how: "answered" | "signed_in" | "signed_out" | "failed"; at: number };
/** An agent that the server can start. The name is for people. The icon is a `data:` address. */
/** `asks`: it has a mode that asks before each step. `last`: null before the first use. Missing: the server is older. */
export type Agent = { id: string; name: string; icon?: string | null; seesImages?: boolean | null; asks?: boolean; last?: LastUse | null };
/** A choice that the agent offers for a session: its model, or how hard it thinks. */
export type AgentOption = {
  id: string;
  name: string;
  category: "model" | "thought_level";
  value: string;
  choices: { value: string; name: string; description: string; group: string | null }[];
};
/** One way to sign in. Everything but `type` and `refused` is the agent's own text. */
export type SignInMethod = {
  id: string;
  name: string;
  description: string;
  type: "agent" | "terminal";
  /** The whole command of a terminal method, with the program first. */
  command: string[];
  env: Record<string, string>;
  /** Why the server won't run this method. */
  refused: string | null;
};
export type SignInLink = { id: string; url: string; message: string };
export type SignInState =
  | { step: "starting" }
  | {
      step: "choose";
      status: "signed_in" | "signed_out" | "not_needed" | "unknown";
      accounts: string[];
      methods: SignInMethod[];
      canSignOut: boolean;
      error: string | null;
    }
  | { step: "working"; methodId: string; link: SignInLink | null }
  | { step: "done" }
  | { step: "closed"; error: string | null };

export type NewSession = { agent: string; folder: string; text: string; worktree?: boolean; options?: Record<string, string>; images?: string[] };
/** A session with choices that older servers don't know. `variables` are names that need a value. */
export type NewChosen = NewSession & { setup: string | null; permission: Permission; apps: string[] | null; variables: string[] };
/** A saved way to start a session. `docs/setups.md` is the contract. Any server of the group can have written it. */
export type Setup = {
  name: string;
  /** Null for the one that is chosen in the form. */
  server: { machine: string; name: string } | null;
  project: SetupProject;
  agent: { id: string; name: string };
  options: Record<string, string>;
  /** For people. */
  model: string | null;
  worktree: boolean;
  permission: Permission;
  text: string;
  apps: SetupApp[] | null;
  variables: string[];
};
export type SetupProject = { name: string; path: string; machine: string; roots: string[]; inside: string };
export type SetupApp = { id: string; app: string; account: string | null; place: string };
/** `by`: the machine that saved it last. */
export type SavedSetup = Setup & { id: string; by: string; at: number };
export type Missing = { what: "project" | "agent" | "model" | "app" | "variable"; words: string };
/** What a setup is on one server. `appNames`: what the accounts in `apps` are called there. */
export type FoundSetup = { folder: string | null; agent: string | null; apps: string[] | null; appNames: string[] | null; missing: Missing[] };
/** `options` and `text` only for a session. */
export type AboutSetup = { project: SetupProject; apps: SetupApp[] | null; options?: Record<string, string>; text?: string };
/** What the agents of a project may use. */
/** `agents`: the ones that may use the app, when these are not all. */
export type SetupChoices = { apps: { id: string; name: string; agents?: string[] | null }[]; variables: string[] };
/** 0 is Monday. `at` is "07:00". Hours count from midnight. */
export type Times = { kind: "days"; days: number[]; at: string } | { kind: "hours"; every: number; minute: number };
export type NewsKind = "issue" | "change" | "comment" | "check";
/** Something new in a project, as this account sees it. `everyone`: also from people outside the project. */
export type FromNews = { kind: "news"; account: string; project: string; what: NewsKind[]; everyone: boolean };
/** Times, or something that happens. A request comes to the server itself, from a program there. */
export type StartsWhen = Times | FromNews | { kind: "request" };
/** What may run without asking, letter for letter. With names, it is a command that gets these secrets. */
export type Allowed = { command: string; names: string[] };
/** Starts a setup at set times, or when something happens, on one server. `docs/schedules.md` is the contract. */
export type Schedule = {
  name: string;
  setup: Setup;
  when: StartsWhen;
  /** Such as Europe/Lisbon. */
  zone: string;
  missed: "skip" | "once";
  commands: Allowed[];
  minutes: number;
  dayRuns: number;
  dayMinutes: number;
  ends: number | null;
};
export type RunState = "working" | "nothing_new" | "news" | "needs_you" | "failed" | "skipped" | "missed" | "refused";
/** `count`: how many times were missed, or how many events were refused. `wanted`: the command that ended it. `about`: the event that started it. */
export type Run = { id: number; planned: number; byHand: boolean; state: RunState; ms: number | null; session: string | null; note: string; count: number; wanted: Allowed | null; about?: string | null };
/** What ADE knows about the events of a schedule. `address` and `hasKey` are for requests. */
export type Events = { lookedAt: number | null; problem: string | null; address: string | null; hasKey: boolean; waiting: number };
/** `agent`: its id on this server. `last`: the last run with a result. `week`: of the last 7 days. */
export type Scheduled = Schedule & { id: string; agent: string | null; paused: "you" | "failures" | "ended" | null; next: number | null; last: Run | null; working: boolean; week: { runs: number; quiet: number; ms: number }; events?: Events | null };
/** `checkedAt`: when the timer looked at the clock last. Null when it has nothing to do. */
export type Schedules = { checkedAt: number | null; now: number; schedules: Scheduled[] };
/** A session with text that other people wrote. */
export type NewGuarded = NewSession & { title: string; outside: Outside };
/** A project that has a session on that server. */
export type ProjectFolder = { path: string; name: string };
/** When a command of a project runs: with a click, in each new copy, or after a session is settled. */
export type CommandTime = "button" | "new_copy" | "settle";
/** `shared`: it is in the file of the repository, and needs a yes before it runs. */
export type ProjectCommand = { id: string; name: string; command: string; when: CommandTime; shared: boolean; allowed: boolean };
/** `path`: the folder of the project itself. `problem`: why the file can't be used. */
export type ProjectCommands = { project: string; path: string; commands: ProjectCommand[]; problem: string | null };
/** The public key for notifications, and whether this phone gets them. */
export type PushState = { key: string; on: boolean };
/** What Git knows about a folder. */
export type FolderInfo = { git: boolean; branch: string | null; dirty: boolean; /** The name of its project. */ project: string; /** Where its branches are pushed, such as `github.com/acme/api`. */ origin?: string | null; /** Without a commit, there is nothing to copy. An older server doesn't say it. */ commits?: boolean };
export type DiffFile = { path: string; patch: string };
export type ChangedFile = DiffFile & {
  oldPath: string | null;
  status: "added" | "changed" | "deleted" | "renamed";
  added: number;
  removed: number;
  binary: boolean;
  /** The patch is over a limit, so some of it is missing. */
  cut: boolean;
};
export type Changes =
  | { git: false }
  /** `more` is the number of files that were left out. */
  | { git: true; rev: number; branch: string | null; base: string; files: ChangedFile[]; more: number };

/** One thing in a folder of a session. */
export type FileEntry = { name: string; kind: "folder" | "file" | "link"; bytes: number };
/** Folders first. `more` is the number of entries that were left out. */
export type Folder = { entries: FileEntry[]; more: number };
/** `cut` means that the text is only the start of the file. */
export type FileContent = { text: string; bytes: number; cut: boolean; binary: boolean; image: Image | null };
/** Best matches first. */
export type FoundFiles = { paths: string[]; more: boolean };

/** A separate copy of a project that ADE made. */
export type Copy = {
  path: string;
  project: string;
  branch: string | null;
  /** Null when counting took too long. */
  bytes: number | null;
  sessionId: string | null;
  /** It has changes that are not committed. Null when Git gave no answer. */
  dirty: boolean | null;
  /** What is gone for good when the copy is deleted. */
  lost: { files: number; names: string[] } | null;
};
/** Where sessions and copies are kept, and how much space they take. */
export type Computer = { data: string; dataBytes: number | null; worktrees: string; copies: Copy[] };

/** The separate copies of a server. `bytes` is null when counting took too long. */
export type CopiesSpace = { count: number; bytes: number | null };

/** What is wrong with a server. Each kind has its own facts. See docs/problems.md. */
export type Problem = {
  id: string;
  kind: "disk";
  level: "warning" | "urgent";
  /** When it began, on the clock of the server. The same until it is over. */
  since: number;
  free: number;
  total: number;
  /** What is on this disk. */
  holds: ("data" | "copies")[];
};

/** A variable of the user. The value of a secret never comes back from the server. */
export type Variable = {
  id: string;
  name: string;
  kind: "plain" | "secret";
  /** Null: all projects. */
  project: Project | null;
  /** Null: both. */
  environment: Environment | null;
  value: string | null;
  createdAt: number;
  updatedAt: number;
  /** Since when there is this value, on any computer. 0: nobody knows. */
  valueAt?: number;
  /** Only for secrets. */
  usedAt: number | null;
  /** It came from a terminal, where an agent can add one, too, and the user has not accepted it yet. */
  unseen: boolean;
};
/** The key is a path that the server chose. Two projects can have the same name. */
export type Project = { key: string; name: string };
/** One command that used secrets. Without a session and an agent, it came from a terminal of the user's computer. */
export type Use = { at: number; sessionId: string; agent: string; command: string; names: string[]; exitCode: number | null };
/** `broken` has the ids of values that can't be opened any more. */
export type Variables = { variables: Variable[]; projects: Project[]; broken: string[]; uses: Use[]; /** The folder of the program `ade`, for the user's PATH. */ programs: string };
export type NewVariable = { name: string; kind: Variable["kind"]; value: string; /** The key of a project. */ project: string | null; environment: Environment | null };
export type SecretAnswer = { result: "saved"; value: string } & Place | { result: "session"; value: string } | { result: "declined" };
export type CommandAnswer = "once" | "session" | "no";
/** Keys that the page found in a message. The server finds the project of the session or the folder. */
export type FoundSecrets = { in: { session: string } | { folder: string }; secrets: { name: string; value: string }[] } & Place;
/** `ade run` in a terminal asks for this. Nobody knows if the user or an agent typed it. */
/** The names of secrets that the user should know something about before a command gets them. */
export type Cautions = {
  /** From a terminal, and not accepted yet. */
  unseen: string[];
  /** Too short to be removed from the output. */
  short: string[];
};
export type TerminalRun = { id: string; at: number; command: string; folder: string; project: string; environment: Environment; names: string[]; cautions?: Cautions };
/** What waits, and what may run again without a question. */
export type TerminalRuns = { runs: TerminalRun[]; allowed: TerminalRun[] };
export type RunAnswer = "once" | "again" | "no";

export type TermMode = "shell" | "flood";

export type ClientMessage =
  | { type: "hello"; token?: string }
  | { type: "subscribe"; sessionId: string; afterSeq: number }
  | { type: "unsubscribe"; sessionId: string }
  | { type: "prompt"; sessionId: string; text: string; images?: string[]; files?: string[]; named?: Named[]; comments?: ImageComment[]; when?: When; outside?: Outside }
  | { type: "waiting_remove"; sessionId: string; id: string }
  | { type: "waiting_now"; sessionId: string; id: string }
  | { type: "waiting_resume"; sessionId: string }
  | { type: "answer"; sessionId: string; rowId: string; optionId: string }
  | { type: "reply"; sessionId: string; rowId: string; result: "answered" | "declined"; content?: Content }
  | { type: "set_option"; sessionId: string; optionId: string; value: string }
  | { type: "stop"; sessionId: string }
  | { type: "retry"; sessionId: string }
  | { type: "after_limit"; sessionId: string; then: AfterLimit }
  | { type: "sign_in_open"; agent: string }
  | { type: "sign_in_start"; agent: string; methodId: string; termId?: number; cols?: number; rows?: number }
  | { type: "sign_in_link"; agent: string; linkId: string; accept: boolean }
  | { type: "sign_in_cancel"; agent: string }
  | { type: "sign_in_close"; agent: string }
  | { type: "sign_out"; agent: string }
  | { type: "term_open"; termId: number; cols: number; rows: number; mode: TermMode; sessionId?: string; /** The id of a button of the project, which the server types into the shell. */ command?: string }
  | { type: "term_input"; termId: number; data: string }
  | { type: "term_resize"; termId: number; cols: number; rows: number }
  | { type: "term_ack"; termId: number; bytes: number }
  | { type: "term_close"; termId: number }
  /** Someone looks at the app now. Only a phone says it, and then gets no notifications. */
  | { type: "watching"; on: boolean }
  | { type: "ping"; id: number };

export type ServerMessage =
  /** An older server sends no problems. */
  | { type: "ready"; sessions: Session[]; problems?: Problem[] }
  /** All of them again. */
  | { type: "problems"; problems: Problem[] }
  | { type: "events"; sessionId: string; events: AdeEvent[] }
  | { type: "reset"; sessionId: string; seq: number }
  | { type: "session"; session: Session }
  /** The user deleted them. */
  | { type: "gone"; sessionIds: string[] }
  | { type: "waiting"; sessionId: string; paused: boolean; messages: Waiting[] }
  /** When a turn starts or ends. */
  | { type: "turn"; sessionId: string; turn: Turn }
  /** Something about the variables changed, so ask for them again. */
  | { type: "variables" }
  /** A terminal asks for a command, or one was answered, so ask for the list again. */
  | { type: "runs" }
  /** Something about the group of this computer changed, so ask for it again. */
  | { type: "shared" }
  /** The accounts at code hosts changed. Only the app on the same computer hears this. */
  | { type: "code" }
  /** A connected app changed, or its tools, so ask for them again. */
  | { type: "tools" }
  /** Something in the marketplace changed, so ask for it again. `agents`: the ones that can be used are not what they were. */
  | { type: "market"; agents: boolean }
  /** The choices of its agent changed, so ask for them again. */
  | { type: "options"; sessionId: string }
  /** The same for the commands of its agent. */
  | { type: "commands"; sessionId: string }
  | { type: "sign_in"; agent: string; state: SignInState }
  | { type: "term_exit"; termId: number; code: number | null }
  /** What runs in front of the shell. Null when nothing does. An older server never says it. */
  | { type: "term_runs"; termId: number; command: string | null }
  /** `agent` means that it is about a sign-in. With `termId`, it is about its terminal. */
  | { type: "error"; message: string; sessionId?: string; agent?: string; termId?: number }
  | { type: "pong"; id: number };

/**
 * Where the server is. Asked again before each attempt, because a restarted server has a new port.
 * Without a token, the browser's cookie says who we are. That is how a phone connects.
 */
export type Endpoint = { url: string; token?: string; /** When the token ends. Without it, never. */ until?: number; /** The address of the other server, when `url` only leads to it. */ address?: string };

/** A computer of the group. `docs/shared-settings.md` says what the parts mean. */
export type Machine = {
  /** Its public key. */
  id: string;
  name: string;
  /** Where this computer reaches it. */
  addresses: string[];
  lastSeen: number | null;
  lastChange: number | null;
  /** How many changes it doesn't have yet. */
  missing: number | null;
  /** The names of the settings in these, at most 100. */
  behind?: string[] | null;
  /** The computers without which it would never have come into the group. */
  through?: string[];
  problem: string | null;
  /** It runs no agents, and only controls other computers. */
  client?: boolean;
  /** The app of that computer may use this server. */
  control: boolean;
  /** What the user said for ssh, when this computer installed it. */
  host?: string | null;
  /** What values are sealed with for this server. It said so itself. Null: its ADE is too old for that. */
  recipient?: string | null;
};
/** A variable for one server, sealed so that only this one can open it. Null takes the variable away there. */
export type SealedBox = { id: string; machine: string; sealed: string | null; /** The label that it should have, sealed like it. For a box that another server made. */ label?: string; /** How old the value is, when it isn't a new one. */ since?: number };
export type Shared = {
  me: string;
  machines: Machine[];
  /** The port for other computers. Without it, this one can't invite. */
  door: number | null;
  /** The computer that removed this one from its last group. */
  removedBy: string | null;
  /** Which servers each variable was sealed for, also those that were removed. Nobody else knows its name. */
  variables?: { id: string; machine: string; at: number; /** How old the value is, when it isn't as new as its box. 0: nobody knows. */ since?: number | null; /** Only that server says it, and this computer can't tell whether it is true. */ claimed?: boolean }[];
  /** Servers that were removed, and had variables. */
  removed?: { id: string; name: string; at: number }[];
  /** All settings of the group. */
  items?: SharedItem[];
  /** More access to this server, which waits for a yes. */
  waiting?: WaitingAccess[];
};
/** What a computer wrote, and when. Another computer, or a newer ADE, can have written anything. */
export type Version = { content: unknown; by: string; at: number };
/** `others`: what other computers wrote at the same time. The later one counts, and these are kept until the next change. */
export type SharedItem = Version & { item: string; others: Version[] };
/** Settled sessions that can go, and those that stay with the reason. `docs/settings.md`. */
export type Cleanup = { settled: number; go: { id: string; title: string; copy: boolean }[]; stay: Staying[] };
export type Staying = { id: string; title: string; why: string };
/** What counts for the limits of use on one server. */
export type Used = { /** Of work, in the last 24 hours. */ ms: number; /** In the last 30 days. */ costs: { currency: string; amount: number }[]; /** Which limit is reached. */ reached: string | null };
export type Cleaned = { gone: string[]; stay: Staying[] };
/** What agents of one server may do on another one. More is later in this list. */
export type Level = "none" | "read" | "ask" | "edit" | "auto" | "full";
/** Null: all projects. An id is from the server that is opened up. */
export type Access = { level: Level; projects: LinkProject[] | null };
export type LinkProject = { id: string; name: string };
/** `now` is what counts, and `by` is the computer that wants it. */
export type WaitingAccess = Access & { from: string; now: Access; by: string };
/** A command that runs again without a yes. `project` is its id. */
export type AllowedCommand = { project: string; command: string; folder: string };
/** The links that lead to one server, as it enforces them now. */
export type Links = { links: (Access & { from: string; lastUsed: number | null; commands: AllowedCommand[] })[]; projects: LinkProject[] };
/** A text, and who stands behind it. */
export type Signed = { body: string; signature: string };
/** The backups of this computer, as `docs/backup.md` says. */
export type BackupState = {
  /** The key that signs them. The words of the user have to say yes to it. */
  computer: string;
  /** Without one, there are no backups. */
  kit: { at: number; /** False when the key that the words said yes to is gone. Then no backup can be made. */ works: boolean } | null;
  has: { settings: number; variables: number; /** Of other servers. */ others: number };
  /** Somebody removed this computer from its group, so new backups have no variables of other servers. */
  removed: boolean;
  /** Settings that have no room in it. */
  leftOut: number;
  /** Variables that are not in it, by the id of their server. */
  missing: { machine: string; count: number }[];
  /** Not in the group any more, and still in new backups: this computer doesn't believe who removed them. */
  former: { machine: string; name: string }[];
  fileAt: number | null;
  repository: { url: string; savedAt: number | null; problem: string | null; /** It saves nothing by itself until the user says so. */ waits: boolean } | null;
};
/** From a repository. `data` is Base64. */
export type BackupFile = { name: string; data: string };
/** The small ones first. `more`: how many others are in the repository, and had no room. */
export type BackupFiles = { files: BackupFile[]; more: number };
/** How much was saved, what was there already and stays, and what this ADE doesn't know or doesn't take. */
export type Restored = { settings: number; variables: number; kept: { settings: number; variables: string[] }; refused: { settings: number; variables: string[] } };
export type CodeHostKind = "github" | "gitlab";
/** What a code host says about a sign-in. */
export type CodeAbout = {
  login: string;
  name: string;
  /** What it may do, with the names of the code host. Null: nobody says. */
  rights: string[] | null;
  endsAt: number | null;
};
/** One sign-in at GitHub or at a GitLab, as `docs/github-gitlab.md` says. It never has the token. */
/** ADE looks at a request for a session, and tells its agent what is new. `docs/issues.md` is the contract. */
export type CodeWatch = {
  id: string;
  /** Without the key of its server, which is `machine`. Nothing: the server that looks. */
  session: string;
  machine: string | null;
  item: CodeRef;
  account: string;
  /** Also comments of people outside the project. */
  everyone: boolean;
  since: number;
  lookedAt: number | null;
  toldAt: number | null;
  /** Comments that the agent didn't get. */
  others: number;
  /** Why it waits, in words of ADE. */
  problem: string | null;
  ended: "merged" | "closed" | "quiet" | "settled" | "gone" | "account" | "replaced" | "copied" | null;
};
export type NewWatch = { session: string; machine: string | null; account: string; project: string; number: number; everyone: boolean };

export type CodeAccount = CodeAbout & {
  id: string;
  kind: CodeHostKind;
  address: string;
  /** What the user calls it, such as Work. */
  givenName: string | null;
  /** `program`: gh or glab has the token. */
  how: "token" | "program";
  /** `ended`: the code host refused it. */
  state: "ok" | "ended";
  /** The code host asked ADE to wait. */
  limitedUntil: number | null;
  certificate: boolean;
  addedAt: number;
};
export type CodeWanted = { kind: CodeHostKind; address: string; how: "token" | "program"; token?: string; certificate?: string; givenName?: string };
/** Whether the user is signed in to gh or glab. */
export type CodeProgram = { state: "missing" | "signed_out" | "ready"; login: string | null };
export type CodeProject = { path: string; name: string; url: string; private: boolean; archived: boolean; branch: string | null };
/** Where the tools of a connected app are, as `docs/connected-apps.md` says: at an address, or in a program on the server. */
export type ToolPlace = { url: string } | { command: string; args: string[] };
export type ToolRule = "allow" | "ask" | "block";
export type AppTool = {
  name: string;
  /** The one that counts now. */
  rule: ToolRule;
  /** Nobody has looked at it like this yet, so it asks. */
  news: "new" | "changed" | null;
  /** At least one. Accounts can have different ones, and a rule counts for all of them. */
  versions: ToolVersion[];
};
/** What the app says about a tool. */
export type ToolVersion = {
  title: string;
  about: string;
  /** Only the app says so. */
  readsOnly: boolean;
  /** As a JSON Schema. */
  arguments: unknown;
  /** What ADE compares. */
  print: string;
  /** The ids of the accounts that have it. */
  accounts: string[];
};
/** One sign-in at a connected app. It never has a value of it. */
export type ToolAccount = {
  id: string;
  /** What the user calls it. */
  name: string | null;
  how: "none" | "fields" | "browser";
  /** The names of its headers or variables. */
  fields: string[];
  /** `rights`: the app wants more than this sign-in may do. */
  state: "ok" | "ended" | "rights";
  wants: string | null;
  tools: number;
  /** Tools that ADE can't give to an agent. */
  leftOut: number;
  lookedAt: number;
  usedAt: number | null;
  addedAt: number;
  /** Keys of projects, or `*` for all. */
  projects: string[];
  /** Ids of agents. Null is all of them. An older server doesn't know it. */
  agents?: string[] | null;
  /** Who used it last: the id of the agent, and the key of its project. */
  usedBy?: { agent: string; project: string } | null;
};
/** What an address says before it is connected. `server`: who gets a sign-in with the browser. `connected`: its name here. */
export type AskedTool = { how: ToolAccount["how"]; name?: string; version?: string; tools?: number; server?: string; connected?: string };
export type ToolApp = {
  id: string;
  name: string;
  place: ToolPlace;
  version: string;
  /** What it calls itself. */
  says: string;
  addedAt: number;
  accounts: ToolAccount[];
  tools: AppTool[];
};
/** `back`: where a browser comes back to after a sign-in. */
export type ToolApps = { apps: ToolApp[]; projects: Project[]; back: string };
/** `fields`: headers, or variables of the program. */
export type NewTool = { place: ToolPlace; name?: string; givenName?: string; fields: [name: string, value: string][] };
/** For a new account, or for a new sign-in of one that is there. */
export type ToolSignIn = ({ place: ToolPlace; name?: string; givenName?: string } | { account: string; /** False: without the rights that an agent needed before. */ more?: false }) & { clientId?: string; clientSecret?: string; /** Who gets the client, as the user saw it. */ server?: string; back: string };
/** The app chooses both places. `opens`: where the page is, from `url` itself. `server`: who gets the sign-in in the end. */
export type StartedSignIn = { id: string; url: string; state: string; opens: string; server: string };
/** What the browser brought. */
export type BroughtBack = { code: string; iss: string | null } | { error: "denied" | "failed" | "over" };
export type MadeAccount = { app: string; account: string };
/** Why a list of the marketplace is not new. */
export type MarketProblem = "unreachable" | "busy" | "strange" | "fewer";
/** What an app asks for. `value`: what the entry puts in. */
export type MarketField = { name: string; about: string; required: boolean; secret: boolean; value: string | null; before: string; after: string };
/** An app of the registry, as `docs/marketplace.md` says. */
export type MarketApp = {
  /** Its name in the registry. */
  id: string;
  name: string;
  version: string;
  about: string;
  /** The domain or the account that the registry has checked. */
  publisher: string;
  /** Who really has this name. */
  looksLike: string | null;
  /** Where its address is, when that isn't at the domain of its publisher. */
  elsewhere: string | null;
  website: string | null;
  repository: string | null;
  ways: { place: ToolPlace; fields: MarketField[] }[];
  /** Ways that ADE can't use. */
  left: string[];
  /** Something in its texts was hidden. */
  hidden: boolean;
  /** What ADE says about one that it has chosen. */
  pick: MarketPick | null;
};
export type MarketPick = { category: string; developer: string; website: string | null; privacy: string | null; terms: string | null; logo: string; examples: string[] };
/** `readAt`: nothing for the list that came with ADE. */
export type MarketApps = { apps: MarketApp[]; readAt: number | null; problem: MarketProblem | null };
export type AgentWay =
  | { kind: "program"; url: string; sha256: string | null; command: string; args: string[]; env: Record<string, string> }
  | { kind: "npm" | "uv"; package: string; version: string; args: string[]; env: Record<string, string> };
/** An agent of the registry, and what this server has of it. */
export type MarketAgent = {
  id: string;
  name: string;
  version: string;
  about: string;
  authors: string[];
  license: string;
  website: string | null;
  repository: string | null;
  /** The agent that really has this name. */
  looksLike: string | null;
  hidden: boolean;
  /** A `data:` address. */
  icon: string | null;
  /** Nothing when there is none for this system. */
  way: AgentWay | null;
  /** What is missing on the server for it. */
  needs: "node" | "uv" | null;
  /** Of everything here that an installation uses. */
  print: string | null;
  /** ADE knows how to tell it that it must ask first. */
  asks: boolean;
  /** `agents.json` of the server has it. */
  ofFile: boolean;
  /** The registry has it no more. */
  gone: boolean;
  update: boolean;
  installed: { version: string; way: AgentWay; at: number; /** Of the download. */ sha256: string | null; skippedScripts: boolean } | null;
  job: { stage: "waits" | "downloads" | "unpacks" | "npm" | "removes"; done: number; total: number | null } | null;
  failed: { code: string; words: string; expected?: string; got?: string; printed?: string } | null;
};
/** `others`: agents that only `agents.json` has. */
export type MarketAgents = { agents: MarketAgent[]; others: Agent[]; readAt: number | null; problem: MarketProblem | null; leftOut: number; canInstall: boolean };
export type Trust = "inside" | "outside" | "unknown";
/** `trust`: whether this person belongs to the project. */
export type CodePerson = { login: string; trust: Trust };
/** An issue, or a pull request or merge request. */
export type CodeItem = {
  kind: "issue" | "change";
  project: string;
  number: number;
  url: string;
  title: string;
  state: "open" | "closed" | "merged";
  draft: boolean;
  author: CodePerson;
  /** 0: unknown. An older server doesn't say it. */
  createdAt?: number;
  updatedAt: number;
  labels: string[];
  comments: number | null;
};
export type CodeChange = {
  /** The branches, and the last commit. */
  from: string;
  to: string;
  commit: string;
  /** The branch is in another project. */
  fork: boolean;
  added: number | null;
  removed: number | null;
  files: number | null;
  /** `no`: it is a draft, closed or merged. */
  merge: "ready" | "checking" | "conflicts" | "blocked" | "no";
  /** GitLab's own reason. */
  reason: string | null;
  approvals: { by: string[]; wanted: number | null; changes: string[] };
};
/** `text` is as it was written, with everything that a page would hide. */
export type CodeDetail = CodeItem & { text: string; change: CodeChange | null };
export type CodeComment = { id: string; author: CodePerson; text: string; at: number; path: string | null; line: number | null; resolved: boolean | null; thread: string; /** The lines that it is about, as they were when it was written. */ code?: CodeLine[] };
/** A line of a change, with its numbers before and after it. */
export type CodeLine = { kind: "same" | "added" | "removed"; old: number | null; new: number | null; text: string };
export type CodeCheck = { id: string; name: string; state: "waiting" | "running" | "passed" | "failed" | "warning" | "skipped"; url: string | null; group: string | null; /** In milliseconds. Null: it isn't over, or nobody says it. */ took?: number | null; /** What went wrong, in the words of the check, and the file that this is about. */ says?: string | null; file?: string | null };
/** `partly`: the sign-in can't see all of them, or there are more. */
export type CodeChecks = { checks: CodeCheck[]; partly: boolean };
/** Which items: one of the user's lists, or the open ones of one project. */
export type CodeList = { list: "review" | "created" | "assigned" } | { project: string; kind: CodeItem["kind"] };
export type NewChange = { project: string; from: string; to: string; title: string; text: string; draft: boolean };
/** `thread`: of the comment that it answers. */
export type NewComment = { project: string; kind: CodeItem["kind"]; number: number; thread: string | null; text: string };
/** An issue or a request, wherever it is. */
export type CodeRef = { app: CodeHostKind; address: string; project: string; kind: CodeItem["kind"]; number: number };
/** What other people wrote, as the agent gets it. Each part is the item itself or one comment. Without an item, a program sent it. See docs/issues.md. */
export type Outside = { item: CodeRef | null; parts: { id?: string | null; title: string; text: string }[] };
/** What the user saw before a push. `seen` and `more` are of the commits. */
export type SeenPush = { commit: string; branch: string; into: string; url: string; seen: string[]; more: number };
/** What a push of the session's branch would do. */
export type Push = {
  /** Null without a branch or a commit. */
  branch: string | null;
  commit: string | null;
  url: string | null;
  /** The same without the way there, such as `github.com/acme/api`. */
  place: string | null;
  /** The main branch there, as far as that computer knows. */
  main: string | null;
  /** Those that are not there yet. `more`: how many others. */
  commits: { id: string; title: string }[];
  more: number;
  /** Something is not committed. */
  dirty: boolean;
  /** Why ADE can't push. */
  problem: string | null;
};
/** What the agents use of a server, and where its programs listen. Only programs of the user of that server count. */
export type Processes = {
  /** The memory of each agent that runs, in bytes, by the id of its session. */
  sessions: Record<string, number>;
  ports: { port: number; /** Not only for programs on that computer. */ open: boolean; program: string; /** Whose agent started the program. */ session: string | null; /** It is ADE itself. */ own: boolean }[];
  /** There were more. */
  more: boolean;
};
/** The computers of the user's Tailscale network, as `docs/install.md` says. */
export type Tailnet = {
  state: "missing" | "signed-out" | "stopped" | "ready" | "unknown";
  /** `ssh`: it lets people in with Tailscale SSH. `direct`: whether the way there has no relay, or null when nothing went there lately. Both are missing on older servers. */
  machines: { name: string; /** Its full name there. */ address: string; system: string; online: boolean; ssh?: boolean; direct?: boolean | null }[];
};
/** What is on a computer that ssh reached. */
export type LookedAt = {
  system: string;
  free: number;
  git: string | null;
  /** Of ADE, when it is there. */
  version: string | null;
  tailnet: string | null;
  /** Of the program that fits. Null: this app has none. */
  size: number | null;
  problem: string | null;
};
/** One installation, update or removal over ssh. What it prints is text from the other computer. */
export type Install = {
  id: string;
  host: string;
  state: "looking" | "looked" | "working" | "reaching" | "done" | "failed";
  found: LookedAt | null;
  steps: { title: string; command: string; state: "runs" | "done" | "failed"; output: string }[];
  problem: string | null;
  /** The id of the server. */
  machine: string | null;
  address: string | null;
};
export type Invitation = { invitation: string; expiresAt: number };
/** What a computer is, and how busy. */
export type About = {
  system: string;
  version: string;
  upSince: number;
  /** `used` is from 0 to 1, over all cores. */
  cpu: { used: number; cores: number };
  memory: { used: number; total: number };
  disk: { free: number; total: number };
  /** The work on the server. The rest of the time is the way there and back. */
  tookMs: number;
};

/** A phone that may connect. The name is the text of whoever typed it there. */
export type Phone = { id: string; name: string; addedAt: number; lastSeenAt: number; connected: boolean };
export type Phones = { address: string | null; port: number | null; phones: Phone[] };
export type PhoneCode = { code: string; expiresAt: number };

// How much the agents worked. See docs/usage.md. `null`, and an empty list of costs, mean that no agent reported it.

export type Sum = {
  sessions: number;
  turns: number;
  ms: number;
  /** Without what came from the cache. */
  input: number | null;
  cached: number | null;
  output: number | null;
  tokens: number | null;
  /** One for each currency. */
  costs: { currency: string; amount: number }[];
};
export type Usage = {
  /** The first turn that the server counted. */
  since: number | null;
  total: Sum;
  /** Each hour or day, also the empty ones. */
  bars: { at: number; total: Sum; agents: ({ agent: string } & Sum)[] }[];
  /** `gaps`: turns without a report. */
  agents: ({ id: string; name: string; gaps: { tokens: number; cost: number } } & Sum)[];
  projects: ({ id: string; name: string } & Sum)[];
  sessions: ({ id: string; title: string; agent: string } & Sum)[];
  /** `chosen`: the agent named none, so this is the one that was chosen in the session. */
  models: ({ name: string | null; chosen: boolean } & Sum)[];
};
export type Count = { id: string; name: string; sessions: number };
export type Year = {
  since: number | null;
  /** Sessions on each day, from 1 January. */
  days: number[];
  /** Turns that began in each hour. */
  hours: number[];
  /** Sessions. */
  months: number[];
  sessions: number;
  ms: number;
  /** Sessions that another agent started. */
  helpers: number;
  agents: Count[];
  projects: Count[];
};
