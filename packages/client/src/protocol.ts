// Message types from docs/speed-test.md and docs/real-agent.md. Later these come from the Rust types.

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
};

export type OptionKind = "allow_once" | "allow_always" | "reject_once" | "reject_always";
/** One way to answer an approval. The name is the agent's own text, the kind is what it does. */
export type Option = { id: string; name: string; kind: OptionKind };
export type NoticeLevel = "info" | "error";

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
  | { kind: "notice"; rowId: string; level: NoticeLevel; text: string }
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
  | { type: "notice"; level: NoticeLevel; text: string }
);

export type RowsPage = { session: Session; rows: Row[]; seq: number };
/** An agent that the server can start. The name is for people. */
export type Agent = { id: string; name: string };
export type NewSession = { agent: string; folder: string; text: string };
export type DiffFile = { path: string; patch: string };

export type TermMode = "shell" | "flood";

export type ClientMessage =
  | { type: "hello"; token: string }
  | { type: "subscribe"; sessionId: string; afterSeq: number }
  | { type: "unsubscribe"; sessionId: string }
  | { type: "prompt"; sessionId: string; text: string }
  | { type: "answer"; sessionId: string; rowId: string; optionId: string }
  | { type: "stop"; sessionId: string }
  | { type: "term_open"; termId: number; cols: number; rows: number; mode: TermMode }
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
  | { type: "term_exit"; termId: number; code: number | null }
  | { type: "error"; message: string; sessionId?: string; termId?: number }
  | { type: "pong"; id: number };

/** Where the server is. Asked again before each attempt, because a restarted server has a new port. */
export type Endpoint = { url: string; token: string };
