import type { Copy, Session } from "@ade/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Notices, readNotice, type Notice, type Shown } from "../../../apps/desktop/src/notices.ts";
import { newsOf, watchForNotices } from "../src/news.ts";
import { copyInUse, copyState, foundWords, removal, searchSettings, space } from "../src/settings-pages.ts";

const session = (part: Partial<Session> = {}) => ({ id: "s1", title: "Fix it", status: "running", statusAt: 1, waiting: null, settled: false, ...part }) as Session;
const copy = (part: Partial<Copy> = {}): Copy => ({ path: "/copies/shop/a", project: "shop", branch: "ade/a", bytes: 10, sessionId: "s1", dirty: false, lost: { files: 0, names: [] }, ...part });

describe("the search in Settings", () => {
  const pages = [
    { id: "computer", rows: [{ name: "Sessions and history", about: "~/data" }, { name: "shop", about: "ade/sessão, 2 MB", words: "separate copies" }] },
    { id: "about", rows: [{ name: "Version", about: "" }] },
  ];
  const found = (query: string) => searchSettings(pages, query).map(({ page, rows }) => [page.id, rows.map(({ name }) => name)]);
  it("finds names and descriptions, by page", () => {
    for (const query of ["SESSAO", "copies"]) expect(found(query)).toEqual([["computer", ["shop"]]]);
    expect(found("history data")).toEqual([["computer", ["Sessions and history"]]]);
    expect(found("o")).toEqual([["computer", ["Sessions and history", "shop"]], ["about", ["Version"]]]);
    expect([found("  "), found("nothing")]).toEqual([[], []]);
  });
  it("counts", () => {
    expect([foundWords(searchSettings(pages, "o")), foundWords(searchSettings(pages, "shop")), foundWords([])]).toEqual(["3 settings found, on 2 pages", "1 setting found, on 1 page", "No setting has these words"]);
  });
});

describe("separate copies", () => {
  it("show their size and state", () => {
    expect([0, 999, 1_000, 9_960, 999_960, 1_234_567_890, null].map(space)).toEqual(["0 bytes", "999 bytes", "1.0 KB", "10 KB", "1.0 MB", "1.2 GB", "Size unknown"]);
    expect(copyState(copy()).words).toBe("Everything is committed");
    expect(copyState(copy({ dirty: true, lost: { files: 1, names: ["a"] } }))).toEqual({ words: "1 file not committed", tone: "needs_you" });
    expect(copyState(copy({ dirty: null, lost: null }))).toEqual({ words: "Git gave no answer", tone: "needs_you" });
    expect([copyInUse(undefined), copyInUse(session()), copyInUse(session({ status: "needs_you" })), copyInUse(session({ status: "done" }))]).toEqual([false, true, true, false]);
  });

  it("are deleted only after saying what is lost, and that the branch stays", () => {
    const clean = removal(copy(), "Fix it");
    expect(clean).toMatchObject({ lose: false, names: [], more: 0, button: "Delete copy" });
    expect(clean.stays).toBe('The branch ade/a stays, with all its commits. You can still read the session "Fix it", but it can\'t go on, because its folder is gone.');
    const dirty = removal(copy({ dirty: true, lost: { files: 5, names: ["a", "b"] } }), undefined);
    expect(dirty).toMatchObject({ lose: true, names: ["a", "b"], more: 3, button: "Delete and lose 5 files", stays: "The branch ade/a stays, with all its commits." });
    expect(dirty.loss).toContain("5 files have changes that are not committed. They will be lost");
    // Without an answer from Git, nobody may think that nothing is lost.
    const unknown = removal(copy({ dirty: null, lost: null, branch: null }), undefined);
    expect(unknown).toMatchObject({ lose: true, button: "Delete and lose the changes" });
    expect(unknown.loss).toContain("An unknown number of files");
  });
});

describe("notifications", () => {
  it("come when a session starts to need the user or finishes", () => {
    const running = session();
    expect(newsOf(running, session({ status: "done", statusAt: 2 }))).toBe("done");
    // Nobody can answer while a schedule works. Its end is the news.
    const schedule = { id: "a", name: "Night", over: false, waits: false };
    const works = session({ status: "running", statusAt: 1, schedule });
    expect(newsOf(works, session({ status: "needs_you", statusAt: 2, waiting: "approval", schedule }))).toBeUndefined();
    expect(newsOf(works, session({ status: "done", statusAt: 2, schedule }))).toBeUndefined();
    const ended = session({ status: "done", statusAt: 2, schedule: { ...schedule, over: true, waits: true } });
    expect(newsOf(session({ status: "done", statusAt: 2, schedule }), ended)).toBe("left");
    expect(newsOf(works, { ...ended, schedule: { ...schedule, over: true } })).toBe("done");
    expect(newsOf(works, { ...ended, settled: true })).toBeUndefined();
    expect(newsOf(ended, { ...ended, schedule: { ...schedule, over: true } })).toBeUndefined();
    expect(newsOf(running, session({ status: "needs_you", statusAt: 2, waiting: "question" }))).toBe("question");
    expect(newsOf(running, session({ status: "needs_you", statusAt: 2, waiting: "value" }))).toBe("value");
    expect(newsOf(running, session({ status: "needs_you", statusAt: 2, waiting: "command" }))).toBe("command");
    const asks = session({ status: "needs_you", statusAt: 2, waiting: "approval" });
    expect([newsOf(asks, { ...asks, title: "Other" }), newsOf(asks, session({ statusAt: 3 })), newsOf(undefined, asks)]).toEqual([undefined, undefined, undefined]);
    // A whole turn between two looks.
    expect(newsOf(session({ status: "done", statusAt: 2 }), session({ status: "done", statusAt: 9 }))).toBe("done");
    expect(newsOf(running, session({ status: "done", settled: true }))).toBeUndefined();
  });

  it("are sent for news only, and not when they are off", () => {
    const saved = new Map<string, string>();
    vi.stubGlobal("localStorage", { getItem: (key: string) => saved.get(key) ?? null });
    let sessions = [session()];
    let tell = () => {};
    const notify = vi.fn();
    watchForNotices({ sessions: () => sessions, onSessionNews: (listener) => { tell = listener; return () => {}; } }, { notify });
    tell();
    sessions = [session({ status: "done", statusAt: 2, title: "Fix\u202E it" })];
    tell();
    tell();
    expect(notify.mock.calls).toEqual([[{ sessionId: "s1", title: "Fix<U+202E> it", state: "done" }]]);
    saved.set("ade:notifications", "off");
    sessions = [session({ status: "needs_you", statusAt: 3, waiting: "approval" })];
    tell();
    expect(notify).toHaveBeenCalledTimes(1);
    vi.unstubAllGlobals();
  });

  it("the shell takes a title and a state, and nothing else", () => {
    const good = { sessionId: "s1", title: "Fix it", state: "done" };
    expect(readNotice({ ...good, body: "rm -rf /" })).toEqual(good);
    expect(readNotice({ ...good, title: ` a\n\u2028b${"x".repeat(500)}` })!.title).toMatch(/^a bx{117}$/);
    for (const bad of [null, "text", {}, { ...good, state: "rm" }, { ...good, sessionId: "" }, { ...good, sessionId: "x".repeat(201) }, { ...good, title: 1 }]) expect(readNotice(bad)).toBeUndefined();
  });

  describe("in the shell", () => {
    beforeEach(() => void vi.useFakeTimers());
    afterEach(() => void vi.useRealTimers());
    const notice = (sessionId: string, state: Notice["state"]): Notice => ({ sessionId, title: `Title ${sessionId}`, state });

    it("come at most every 5 seconds, and then say how many", () => {
      const shown: Shown[] = [];
      const notices = new Notices((next) => void shown.push(next), () => false);
      notices.add(notice("a", "approval"));
      expect(shown).toEqual([{ title: "Title a", body: "Needs your approval", sessionId: "a" }]);
      for (const [id, state] of [["b", "approval"], ["c", "question"], ["d", "done"], ["b", "done"]] as const) notices.add(notice(id, state));
      vi.advanceTimersByTime(4_999);
      expect(shown.length).toBe(1);
      vi.advanceTimersByTime(1);
      // Only the newest state of each session counts.
      expect(shown[1]).toEqual({ title: "3 sessions", body: "1 needs you, 2 are done", sessionId: undefined });
      vi.advanceTimersByTime(20_000);
      expect(shown.length).toBe(2);
      notices.add(notice("e", "question"));
      expect(shown[2]).toEqual({ title: "Title e", body: "Has a question", sessionId: "e" });
    });

    it("don't come while the window is in front", () => {
      const shown: Shown[] = [];
      let inFront = true;
      const notices = new Notices((next) => void shown.push(next), () => inFront);
      notices.add(notice("a", "done"));
      inFront = false;
      notices.add(notice("b", "done"));
      notices.add(notice("c", "done"));
      inFront = true;
      vi.advanceTimersByTime(20_000);
      expect(shown.map(({ sessionId }) => sessionId)).toEqual(["b"]);
    });
  });
});
