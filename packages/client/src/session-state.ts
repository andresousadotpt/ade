import type { AdeEvent, PlanEntry, Row, RowsPage } from "./protocol.ts";
import type { Ledger } from "./stats.ts";

export const PAGE_SIZE = 100;
/** The newest rows always stay in memory: they grow, they are cached, and "go to the end" needs them. */
export const TAIL_ROWS = 100;

/** Nothing can change this row any more. */
function finished(row: Row): boolean {
  switch (row.type) {
    case "text": return row.done;
    // The size after a compaction can come with the next answer.
    case "tool": return row.state !== "running" && (!row.compaction || row.compaction.after !== undefined);
    case "ask":
    case "question": return row.state !== "open";
    case "secret":
    case "proposal": return row.state !== "waiting";
    case "command": return row.state !== "waiting" && row.state !== "running";
    default: return true;
  }
}

/** A card above the composer waits for the user because of this row. An approval is no such row: the desktop shows it in the chat. */
function needsCard(row: Row): row is CardRow {
  return row.type === "question" ? row.state === "open" : (row.type === "secret" || row.type === "command" || row.type === "proposal") && row.state === "waiting";
}

/** Parts of a list of rows, each from a start up to an end that is not in it. */
export type Runs = [start: number, end: number][];
export type QuestionRow = Extract<Row, { type: "question" }>;
export type SecretRow = Extract<Row, { type: "secret" }>;
export type CommandRow = Extract<Row, { type: "command" }>;
export type ProposalRow = Extract<Row, { type: "proposal" }>;
export type AskRow = Extract<Row, { type: "ask" }>;
export type CardRow = QuestionRow | SecretRow | CommandRow | ProposalRow;
export type ApplyResult = "applied" | "ignored" | "gap";

/** A saved copy of the end of a session. Rows, number and count always belong together. */
export type Snapshot = { rows: Row[]; seq: number; rowCount: number; plan?: PlanEntry[] | null; /** Rows that wait for the user, also when they are older than `rows`. */ open?: Row[]; /** The last time that the user went back, as the number of its event. */ back?: number };

/**
 * The rows of one session that are in memory, by index. Most of a long session is missing.
 *
 * Row objects are never changed in place. A row that changes gets a new object, so "same object"
 * means "nothing to draw".
 */
export class SessionState {
  readonly id: string;
  /** Last event folded into this state. The resume point. */
  lastSeq = 0;
  rowCount = 0;
  /** False until a snapshot arrives from the cache or the server. */
  loaded = false;

  /** Changed since the last takeChanges(). */
  readonly dirtyRows = new Set<number>();
  countChanged = false;
  /** The last event with which the user went back to an earlier message, or 0. Undefined when this server can't do that. */
  back: number | undefined;
  /** Rows from this one on are not those from before that event. */
  #cut = 0;
  /** The plan of the running turn. */
  plan: PlanEntry[] | null = null;
  /** Indexes of the rows that have a card. They are never forgotten. */
  readonly #cards = new Set<number>();
  /** The same for approvals that are open. */
  readonly #asks = new Set<number>();

  #rows = new Map<number, Row>();
  #indexById = new Map<string, number>();
  #maxRows: number;
  #ledger: Ledger | undefined;
  /** Rows that got an event while they were not in memory and a page request was on its way. */
  #touched = new Map<string, number>();
  #requests = 0;

  constructor(id: string, maxRows: number, ledger?: Ledger) {
    this.id = id;
    this.#maxRows = Math.max(maxRows, TAIL_ROWS * 2);
    this.#ledger = ledger;
  }

  get rowsInMemory(): number {
    return this.#rows.size;
  }

  row(index: number): Row | undefined {
    return this.#rows.get(index);
  }

  /** The oldest row that has a card. */
  get card(): CardRow | undefined {
    if (this.#cards.size === 0) return undefined;
    return this.#rows.get(Math.min(...this.#cards)) as CardRow;
  }

  /** The oldest approval that is open. */
  get ask(): AskRow | undefined {
    if (this.#asks.size === 0) return undefined;
    return this.#rows.get(Math.min(...this.#asks)) as AskRow;
  }

  /** How many approvals are open. */
  get askCount(): number {
    return this.#asks.size;
  }

  /** The oldest question that is open. Other cards can be older. */
  get question(): QuestionRow | undefined {
    for (const index of [...this.#cards].sort((a, b) => a - b)) {
      const row = this.#rows.get(index);
      if (row?.type === "question") return row;
    }
    return undefined;
  }

  apply(event: AdeEvent): ApplyResult {
    if (event.seq <= this.lastSeq) return "ignored";
    if (event.seq !== this.lastSeq + 1) return "gap";
    this.lastSeq = event.seq;
    this.#ledger?.folded(this.id, event.seq);
    this.#fold(event);
    return "applied";
  }

  #fold(event: AdeEvent): void {
    if (event.kind === "status") {
      if (event.status === "done") this.plan = null;
      return;
    }
    const { seq, ts, rowId } = event;
    if (event.kind === "back") {
      // All of them, because a page can have brought some that no event has made yet.
      for (const index of [...this.#rows.keys()]) if (index >= event.row) { this.#drop(index); this.dirtyRows.add(index); }
      [this.rowCount, this.countChanged, this.plan, this.back, this.#cut] = [event.row, true, null, seq, event.row];
      return;
    }
    if (event.kind === "user") {
      this.#append({ id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts, type: "user", text: event.text, ...(event.images?.length ? { images: event.images } : {}), ...(event.files?.length ? { files: event.files } : {}), ...(event.named?.length ? { named: event.named } : {}), ...(event.comments?.length ? { comments: event.comments } : {}), ...(event.from ? { from: event.from } : {}), ...(event.outside ? { outside: event.outside } : {}) });
      return;
    }
    if (event.kind === "plan") this.plan = event.entries;
    if ((event.kind === "plan" || event.kind === "image") && !this.#indexById.has(rowId) && (event.index ?? this.rowCount) >= this.rowCount) {
      const base = { id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts };
      this.#append(event.kind === "plan" ? { ...base, type: "plan", entries: event.entries } : { ...base, type: "images", images: [event.image] });
      return;
    }
    if (event.kind === "text_start") {
      this.#append({ id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts, type: "text", text: "", done: false });
      return;
    }
    if (event.kind === "tool_start") {
      this.#append({
        id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts,
        type: "tool", verb: event.verb, target: event.target, state: "running", result: "", preview: "", outputBytes: 0, ...(event.app ? { app: event.app } : {}), ...(event.compaction ? { compaction: event.compaction } : {}), ...(event.thought ? { thought: true } : {}),
      });
      return;
    }

    if (event.kind === "ask") {
      const { title, detail, detailBytes, options } = event;
      this.#append({
        id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts,
        type: "ask", title, detail, detailBytes, options, state: "open", answer: null, ...(event.tool === undefined ? {} : { tool: event.tool }),
      });
      return;
    }
    if (event.kind === "question") {
      const { message, fields } = event;
      this.#append({ id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts, type: "question", message, fields, state: "open", content: null });
      return;
    }
    if (event.kind === "notice") {
      this.#append({ id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts, type: "notice", level: event.level, text: event.text, action: event.action });
      return;
    }

    if (event.kind === "secret") {
      const { name, reason, usedFor, environment, project } = event;
      this.#append({ id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts, type: "secret", name, reason, usedFor, environment, project, state: "waiting", savedFor: null });
      return;
    }
    if (event.kind === "command") {
      const { command, names, environment, folder, state, write, server, code, again, helper } = event;
      const place = { ...(write === undefined ? {} : { write }), ...(server ? { server } : {}), ...(code ? { code } : {}), ...(again ? { again } : {}), ...(helper ? { helper } : {}) };
      this.#append({ id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts, type: "command", command, names, environment, folder, state, exitCode: null, ms: null, hidden: 0, ...place });
      return;
    }

    if (event.kind === "page") {
      this.#append({ id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts, type: "page", title: event.title, height: event.height });
      return;
    }
    if (event.kind === "proposal") {
      const { what, title, text, to, commentId, item } = event;
      this.#append({ id: rowId, index: 0, firstSeq: seq, lastSeq: seq, ts, type: "proposal", what, title, text, to, commentId, item, state: "waiting", url: null });
      return;
    }

    const index = this.#indexById.get(rowId);
    const row = index === undefined ? undefined : this.#rows.get(index);
    if (index === undefined || !row) {
      if (this.#requests > 0) this.#touched.set(rowId, seq);
      return;
    }
    // A page can be newer than this state. Its rows then already contain this event.
    if (row.lastSeq >= seq) return;

    let next: Row | undefined;
    if (event.kind === "text_delta" && row.type === "text") next = { ...row, text: row.text + event.text, lastSeq: seq };
    else if (event.kind === "text_end" && row.type === "text") next = { ...row, done: true, lastSeq: seq };
    else if (event.kind === "tool_update" && row.type === "tool") {
      const { app: _, ...rest } = row;
      next = { ...rest, verb: event.verb, target: event.target, lastSeq: seq, ...(event.app ? { app: event.app } : {}) };
    } else if (event.kind === "ask_end" && row.type === "ask") {
      next = { ...row, state: event.answer === null ? "cancelled" : "answered", answer: event.answer, lastSeq: seq };
    } else if (event.kind === "question_end" && row.type === "question") next = { ...row, state: event.result, content: event.content, lastSeq: seq };
    else if (event.kind === "tool_end" && row.type === "tool") {
      next = {
        ...row, state: event.ok ? "ok" : "failed", result: event.result,
        preview: event.preview, outputBytes: event.outputBytes, lastSeq: seq, ...(event.exitCode === undefined ? {} : { exitCode: event.exitCode }), ...(event.ms === undefined ? {} : { ms: event.ms }), ...(event.images?.length ? { images: event.images } : {}), ...(event.compaction ? { compaction: event.compaction } : {}),
      };
    } else if (event.kind === "plan" && row.type === "plan") next = { ...row, entries: event.entries, lastSeq: seq };
    else if (event.kind === "image" && row.type === "images") next = { ...row, images: [...row.images, event.image], lastSeq: seq };
    else if (event.kind === "secret_end" && row.type === "secret") next = { ...row, state: event.state, savedFor: event.savedFor, lastSeq: seq };
    else if (event.kind === "proposal_end" && row.type === "proposal") next = { ...row, state: event.state, url: event.url, lastSeq: seq };
    else if (event.kind === "command_start" && row.type === "command") next = { ...row, state: "running", lastSeq: seq };
    else if (event.kind === "command_away" && row.type === "command") next = { ...row, ...(row.server ? { server: { ...row.server, stage: event.stage, session: event.session ?? row.server.session } } : {}), ...(event.code ? { code: event.code } : {}), lastSeq: seq };
    else if (event.kind === "helper" && row.type === "command") next = { ...row, helper: event.helper, lastSeq: seq };
    else if (event.kind === "command_end" && row.type === "command") next = { ...row, state: event.state, exitCode: event.exitCode, ms: event.ms, hidden: event.hidden, ...(event.problem === undefined ? {} : { problem: event.problem }), lastSeq: seq };
    if (next) this.#put(next);
  }

  #append(row: Row): void {
    row.index = this.rowCount++;
    this.countChanged = true;
    this.#put(row);
  }

  #put(row: Row): void {
    const before = this.#rows.get(row.index);
    if (before && before.id !== row.id) this.#indexById.delete(before.id);
    this.#rows.set(row.index, row);
    this.#indexById.set(row.id, row.index);
    this.dirtyRows.add(row.index);
    if (needsCard(row)) this.#cards.add(row.index);
    else this.#cards.delete(row.index);
    if (row.type === "ask" && row.state === "open") this.#asks.add(row.index);
    else this.#asks.delete(row.index);
  }

  #drop(index: number): void {
    const row = this.#rows.get(index);
    if (!row) return;
    this.#rows.delete(index);
    this.#cards.delete(index);
    this.#asks.delete(index);
    this.#indexById.delete(row.id);
  }

  /** Start from the last rows of a session. Used for the cache, the first load and after `reset`. */
  loadTail(snapshot: Snapshot): void {
    const older = this.loaded && snapshot.seq >= this.lastSeq && snapshot.rowCount >= this.rowCount && (snapshot.back ?? 0) <= this.lastSeq;
    for (const [index, row] of [...this.#rows]) {
      // Finished rows never change, so keep them for a reader who scrolled up.
      if (!older || !finished(row)) {
        this.#drop(index);
        this.dirtyRows.add(index);
      }
    }
    this.lastSeq = snapshot.seq;
    this.rowCount = snapshot.rowCount;
    this.plan = snapshot.plan ?? null;
    [this.back, this.#cut] = [snapshot.back, 0];
    this.loaded = true;
    this.countChanged = true;
    this.#touched.clear();
    this.#ledger?.rebase(this.id, snapshot.seq);
    for (const row of [...(snapshot.open ?? []), ...snapshot.rows]) this.#put(row);
  }

  /** Call when a page request starts, and call the returned function when it ends. */
  beginRequest(): () => void {
    this.#requests++;
    let ended = false;
    return () => {
      if (ended) return;
      ended = true;
      if (--this.#requests === 0) this.#touched.clear();
    };
  }

  /**
   * Add a page of older rows. Call before the function from beginRequest().
   * Returns false when a row missed an event on the way and the page must be fetched again.
   */
  addPage(page: Pick<RowsPage, "rows"> & { seq?: number }): boolean {
    let fresh = true;
    const isOld = page.seq !== undefined && page.seq < (this.back ?? 0);
    for (const row of page.rows) {
      if (isOld && row.index >= this.#cut) {
        fresh = false;
        continue;
      }
      // Rows this state has not reached yet are created by their own events.
      if (row.index >= this.rowCount) continue;
      const have = this.#rows.get(row.index);
      if (have && have.lastSeq >= row.lastSeq) continue;
      if ((this.#touched.get(row.id) ?? 0) > row.lastSeq) {
        fresh = false;
        continue;
      }
      this.#put(row);
    }
    return fresh;
  }

  /** Forget the rows furthest from `center`, a page at a time, until the limit holds. Rows that are needed stay. */
  trim(center: number, maxRows = this.#maxRows, needed: Runs = []): void {
    if (this.#rows.size <= maxRows) return;
    const pages = new Map<number, number[]>();
    for (const index of this.#rows.keys()) {
      if (index >= this.rowCount - TAIL_ROWS || this.#cards.has(index) || this.#asks.has(index)) continue;
      const page = Math.floor(index / PAGE_SIZE);
      const list = pages.get(page);
      if (list) list.push(index);
      else pages.set(page, [index]);
    }
    const middle = center / PAGE_SIZE - 0.5;
    const far = [...pages.keys()].sort((a, b) => Math.abs(b - middle) - Math.abs(a - middle));
    for (const page of far) {
      if (this.#rows.size <= maxRows) return;
      for (const index of pages.get(page)!) if (!needed.some(([start, end]) => index >= start && index < end)) this.#drop(index);
    }
  }

  tail(limit = TAIL_ROWS): Snapshot {
    const rows: Row[] = [];
    // Only an unbroken run up to the end is worth saving.
    for (let i = this.rowCount - 1; i >= 0 && rows.length < limit; i--) {
      const row = this.#rows.get(i);
      if (!row) break;
      rows.push(row);
    }
    rows.reverse();
    const first = rows[0]?.index ?? 0;
    const open = [...this.#cards, ...this.#asks].filter((index) => index < first).map((index) => this.#rows.get(index)!);
    return { rows, seq: this.lastSeq, rowCount: this.rowCount, plan: this.plan, ...(open.length > 0 ? { open } : {}), ...(this.back === undefined ? {} : { back: this.back }) };
  }

  takeChanges(): { rows: number[]; count: boolean } {
    const changes = { rows: [...this.dirtyRows], count: this.countChanged };
    this.dirtyRows.clear();
    this.countChanged = false;
    return changes;
  }
}
