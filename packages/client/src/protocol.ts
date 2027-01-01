// Message types from docs/speed-test.md, docs/real-agent.md and docs/sessions.md. Later these come from the Rust types.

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
  | { kind: "user"; rowId: string; text: string }
  | { kind: "text_start"; rowId: string }
  | { kind: "text_delta"; rowId: string; text: string }
  | { kind: "text_end"; rowId: string }
  | { kind: "tool_start"; rowId: string; verb: string; target: string }
  | { kind: "tool_update"; rowId: string; verb: string; target: string }
  | { kind: "tool_end"; rowId: string; ok: boolean; result: string; preview: string; outputBytes: number }
  | { kind: "ask"; rowId: string; title: string; detail: string; detailBytes: number; options: Option[] }
  | { kind: "ask_end"; rowId: string; answer: string | null }
  | { kind: "question"; rowId: string; message: string; fields: Field[] }
  | { kind: "question_end"; rowId: string; result: "answered" | "declined" | "cancelled"; content: Content | null }
  | { kind: "notice"; rowId: string; level: NoticeLevel; text: string; action?: NoticeAction }
  | { kind: "status"; status: SessionStatus }
);

export type Row = { id: string; index: number; firstSeq: number; lastSeq: number; ts: number } & (
  | { type: "user"; text: string }
  | { type: "text"; text: string; done: boolean }
  | {
      type: "tool";
      verb: string;
      target: string;
      state: "running" | "ok" | "failed";
      result: string;
      preview: string;
      outputBytes: number;
    }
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

export type RowsPage = { session: Session; rows: Row[]; seq: number };
/** An agent that the server can start. The name is for people. The icon is a `data:` address. */
export type Agent = { id: string; name: string; icon?: string | null };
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

export type NewSession = { agent: string; folder: string; text: string; worktree?: boolean; options?: Record<string, string> };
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

export type TermMode = "shell" | "flood";

export type ClientMessage =
  | { type: "hello"; token?: string }
  | { type: "subscribe"; sessionId: string; afterSeq: number }
  | { type: "unsubscribe"; sessionId: string }
  | { type: "prompt"; sessionId: string; text: string }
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
