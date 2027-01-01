// Message types from docs/speed-test.md, docs/real-agent.md, docs/sessions.md and docs/chat.md. Later these come from the Rust types.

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
  waiting: "approval" | "question" | null;
  /** The user decided that it needs nothing more. */
  settled: boolean;
  branch: string | null;
  /** ADE made a separate copy of the project for it. */
  worktree: boolean;
  /** Null without Git. `rev` grows when the content differs from the last look. */
  changes: { rev: number; files: number; added: number; removed: number } | null;
  /** The name for people. */
  model: string | null;
  /** Where it works. Null for a made-up session. */
  folder: string | null;
  /** Its agent can read a message in the middle of a turn. */
  steers: boolean;
  /** Its agent takes images. Otherwise it gets the path of the file. Missing while the server doesn't know. */
  seesImages?: boolean | null;
};

/** `id` is the SHA-256 of the file. The server read the rest from the file itself. The name is someone's own text. */
export type Image = {
  id: string;
  type: "image/png" | "image/jpeg" | "image/gif" | "image/webp";
  width: number;
  height: number;
  bytes: number;
  name: string;
};

/** When the agent reads a message that waits. */
export type When = "next_step" | "after_turn";
export type Waiting = { id: string; text: string; images: Image[]; when: When };
export type PlanEntry = { text: string; status: "pending" | "in_progress" | "completed" };

/** An image of a session, and the index of its row. */
export type PlacedImage = { row: number; image: Image };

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
};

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

export type OptionKind = "allow_once" | "allow_always" | "reject_once" | "reject_always";
/** One way to answer an approval. The name is the agent's own text, the kind is what it does. */
export type Option = { id: string; name: string; kind: OptionKind };
export type NoticeLevel = "info" | "error";
/** What the user can do about a notice. */
export type NoticeAction = "sign_in";

export type AdeEvent = { seq: number; ts: number } & (
  | { kind: "user"; rowId: string; text: string; images?: Image[] }
  | { kind: "text_start"; rowId: string }
  | { kind: "text_delta"; rowId: string; text: string }
  | { kind: "text_end"; rowId: string }
  | { kind: "tool_start"; rowId: string; verb: string; target: string }
  | { kind: "tool_update"; rowId: string; verb: string; target: string }
  | { kind: "tool_end"; rowId: string; ok: boolean; result: string; preview: string; outputBytes: number; images?: Image[] }
  /** These two make a row or change one. Without `index`, nobody could tell which while the row is not in memory. */
  | { kind: "image"; rowId: string; index?: number; image: Image }
  | { kind: "plan"; rowId: string; index?: number; entries: PlanEntry[] }
  | { kind: "ask"; rowId: string; title: string; detail: string; detailBytes: number; options: Option[] }
  | { kind: "ask_end"; rowId: string; answer: string | null }
  | { kind: "question"; rowId: string; message: string; fields: Field[] }
  | { kind: "question_end"; rowId: string; result: "answered" | "declined" | "cancelled"; content: Content | null }
  | { kind: "notice"; rowId: string; level: NoticeLevel; text: string; action?: NoticeAction }
  | { kind: "status"; status: SessionStatus }
);

export type Row = { id: string; index: number; firstSeq: number; lastSeq: number; ts: number } & (
  | { type: "user"; text: string; images?: Image[] }
  | { type: "text"; text: string; done: boolean }
  | {
      type: "tool";
      verb: string;
      target: string;
      state: "running" | "ok" | "failed";
      result: string;
      preview: string;
      outputBytes: number;
      images?: Image[];
    }
  | { type: "images"; images: Image[] }
  | { type: "plan"; entries: PlanEntry[] }
  | {
      type: "ask";
      title: string;
      /** The start of the command or change. All of it when it is `detailBytes` long. */
      detail: string;
      detailBytes: number;
      options: Option[];
      state: "open" | "answered" | "cancelled";
      answer: string | null;
    }
  | { type: "question"; message: string; fields: Field[]; state: "open" | "answered" | "declined" | "cancelled"; content: Content | null }
  | { type: "notice"; level: NoticeLevel; text: string; action?: NoticeAction }
);

/** `plan` is the plan of the running turn. */
export type RowsPage = { session: Session; rows: Row[]; seq: number; plan?: PlanEntry[] | null };
/** An agent that the server can start. The name is for people. The icon is a `data:` address. */
export type Agent = { id: string; name: string; icon?: string | null; seesImages?: boolean | null };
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
/** What Git knows about a folder. */
export type FolderInfo = { git: boolean; branch: string | null; dirty: boolean };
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

export type TermMode = "shell" | "flood";

export type ClientMessage =
  | { type: "hello"; token?: string }
  | { type: "subscribe"; sessionId: string; afterSeq: number }
  | { type: "unsubscribe"; sessionId: string }
  | { type: "prompt"; sessionId: string; text: string; images?: string[]; when?: When }
  | { type: "waiting_remove"; sessionId: string; id: string }
  | { type: "waiting_now"; sessionId: string; id: string }
  | { type: "waiting_resume"; sessionId: string }
  | { type: "answer"; sessionId: string; rowId: string; optionId: string }
  | { type: "reply"; sessionId: string; rowId: string; result: "answered" | "declined"; content?: Content }
  | { type: "set_option"; sessionId: string; optionId: string; value: string }
  | { type: "stop"; sessionId: string }
  | { type: "retry"; sessionId: string }
  | { type: "sign_in_open"; agent: string }
  | { type: "sign_in_start"; agent: string; methodId: string; termId?: number; cols?: number; rows?: number }
  | { type: "sign_in_link"; agent: string; linkId: string; accept: boolean }
  | { type: "sign_in_cancel"; agent: string }
  | { type: "sign_in_close"; agent: string }
  | { type: "sign_out"; agent: string }
  | { type: "term_open"; termId: number; cols: number; rows: number; mode: TermMode; sessionId?: string }
  | { type: "term_input"; termId: number; data: string }
  | { type: "term_resize"; termId: number; cols: number; rows: number }
  | { type: "term_ack"; termId: number; bytes: number }
  | { type: "term_close"; termId: number }
  | { type: "ping"; id: number };

export type ServerMessage =
  | { type: "ready"; sessions: Session[] }
  | { type: "events"; sessionId: string; events: AdeEvent[] }
  | { type: "reset"; sessionId: string; seq: number }
  | { type: "session"; session: Session }
  | { type: "waiting"; sessionId: string; paused: boolean; messages: Waiting[] }
  /** When a turn starts or ends. */
  | { type: "turn"; sessionId: string; turn: Turn }
  /** The choices of its agent changed, so ask for them again. */
  | { type: "options"; sessionId: string }
  | { type: "sign_in"; agent: string; state: SignInState }
  | { type: "term_exit"; termId: number; code: number | null }
  /** `agent` means that it is about a sign-in. With `termId`, it is about its terminal. */
  | { type: "error"; message: string; sessionId?: string; agent?: string; termId?: number }
  | { type: "pong"; id: number };

/**
 * Where the server is. Asked again before each attempt, because a restarted server has a new port.
 * Without a token, the browser's cookie says who we are. That is how a phone connects.
 */
export type Endpoint = { url: string; token?: string };

/** A phone that may connect. The name is the text of whoever typed it there. */
export type Phone = { id: string; name: string; addedAt: number; lastSeenAt: number; connected: boolean };
export type Phones = { address: string | null; port: number | null; phones: Phone[] };
export type PhoneCode = { code: string; expiresAt: number };
