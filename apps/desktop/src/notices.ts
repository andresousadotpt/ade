/** What a session can tell someone who is not looking at it. */
export type NoticeState = "approval" | "question" | "value" | "command" | "proposal" | "done" | "left" | "limit" | "back";
export type Notice = { sessionId: string; title: string; state: NoticeState };
/** Without a session, it is about several. */
export type Shown = { title: string; body: string; sessionId: string | undefined };

const WORDS = new Map<unknown, string>([["approval", "Needs your approval"], ["question", "Has a question"], ["value", "Needs a value"], ["command", "Needs your approval"], ["proposal", "Wrote something for you to send"], ["done", "Done"], ["left", "Needs you to go on"], ["limit", "Reached a limit"], ["back", "Back from Snoozed"]]);
const LONGEST = { id: 200, title: 120 };
const PAUSE = 5_000;

/** Never trust the page here: only a title and one of these states get through, and our own words are shown. */
export function readNotice(value: unknown): Notice | undefined {
  if (typeof value !== "object" || value === null) return undefined;
  const { sessionId, title, state } = value as Record<string, unknown>;
  if (typeof sessionId !== "string" || sessionId === "" || sessionId.length > LONGEST.id) return undefined;
  if (typeof title !== "string" || !WORDS.has(state)) return undefined;
  const line = title.replace(/[\p{Cc}\p{Zl}\p{Zp}]+/gu, " ").trim();
  return { sessionId, title: [...line].slice(0, LONGEST.title).join("") || "A session", state: state as NoticeState };
}

/** Shows at most one notification every 5 seconds. What comes in between is put together. */
export class Notices {
  #show: (shown: Shown) => void;
  #inFront: () => boolean;
  /** The newest state of each session. */
  #waiting = new Map<string, Notice>();
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(show: (shown: Shown) => void, inFront: () => boolean) {
    this.#show = show;
    this.#inFront = inFront;
  }

  add(notice: Notice): void {
    if (this.#inFront()) return;
    this.#waiting.set(notice.sessionId, notice);
    if (this.#timer === undefined) this.#flush();
  }

  #flush = (): void => {
    this.#timer = undefined;
    const all = [...this.#waiting.values()];
    this.#waiting.clear();
    // The user came back, and sees it in the list.
    if (all.length === 0 || this.#inFront()) return;
    this.#timer = setTimeout(this.#flush, PAUSE);
    this.#show(together(all));
  };
}

function together(all: Notice[]): Shown {
  const [first] = all;
  if (all.length === 1) return { title: first!.title, body: WORDS.get(first!.state)!, sessionId: first!.sessionId };
  const done = all.filter(({ state }) => state === "done").length;
  const need = all.length - done;
  const body = [need > 0 && `${need} ${need === 1 ? "needs" : "need"} you`, done > 0 && `${done} ${done === 1 ? "is" : "are"} done`].filter(Boolean).join(", ");
  return { title: `${all.length} sessions`, body, sessionId: undefined };
}
