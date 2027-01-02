import { describe, expect, it } from "vitest";
import { askHeight, askTitle, changeParts, effect, isPlain, LONGEST_DETAIL, outcome, shownDetail, type AskRow } from "../src/approval.ts";
import { ClickGuard, SETTLE } from "../src/click-guard.ts";
import { withoutSent } from "../src/drafts.ts";
import { showHidden } from "../src/hidden-characters.ts";
import { setMetrics } from "../src/metrics.ts";

const bytes = (text: string) => new TextEncoder().encode(text).length;
const ask = (part: Partial<AskRow> = {}): AskRow => ({
  id: "a", index: 0, firstSeq: 1, lastSeq: 1, ts: 0, type: "ask", title: "Run a command", detail: "ls", detailBytes: bytes(part.detail ?? "ls"),
  options: [{ id: "y", name: "Yes", kind: "allow_once" }, { id: "n", name: "No", kind: "reject_once" }], state: "open", answer: null, ...part,
});

describe("showHidden", () => {
  it("leaves normal text alone", () => {
    for (const text of ["ls -la\n\tcat 'olá' | grep 日本", "全角　スペース", "👩‍💻 ❤️ 👍🏽 👩🏽‍🚀", "שלום", ""]) expect(showHidden(text)).toEqual({ text, count: 0 });
  });

  it("shows control, direction and invisible characters", () => {
    expect(showHidden("a\u001b[2Kb\u0000\u007f\u0085")).toEqual({ text: "a<U+001B>[2Kb<U+0000><U+007F><U+0085>", count: 4 });
    expect(showHidden("rm \u202Etxt.exe\u2066\u200F")).toEqual({ text: "rm <U+202E>txt.exe<U+2066><U+200F>", count: 3 });
    expect(showHidden("a\u200Bb\u00A0c\u00ADd\uFEFFe\u3164f\u2800")).toEqual({ text: "a<U+200B>b<U+00A0>c<U+00AD>d<U+FEFF>e<U+3164>f<U+2800>", count: 6 });
    expect(showHidden("tag\u{E0041}\u200Dx\uFE0F")).toEqual({ text: "tag<U+E0041><U+200D>x<U+FE0F>", count: 3 });
    expect(showHidden("a\u2028b\u2029")).toEqual({ text: "a<U+2028>b<U+2029>", count: 2 });
  });

  it("counts a carriage return only where it hides something", () => {
    expect(showHidden("one\r\ntwo\rthree")).toEqual({ text: "one<U+000D>\ntwo<U+000D>three", count: 1 });
  });

  it("counts what the server already named", () => {
    expect(showHidden("rm <U+202E>x<U+000D>\n")).toEqual({ text: "rm <U+202E>x<U+000D>\n", count: 1 });
  });
});

describe("shownDetail", () => {
  it("is complete only when every byte is there", () => {
    expect(shownDetail(ask({ detail: "echo olá" }), undefined, "no")).toEqual({ text: "echo olá", complete: true, state: "complete" });
    const cut = ask({ detail: "abc", detailBytes: 6 });
    expect(shownDetail(cut, undefined, "no")).toMatchObject({ complete: false, state: "missing" });
    expect(shownDetail(cut, undefined, "busy")).toMatchObject({ complete: false, state: "loading" });
    expect(shownDetail(cut, undefined, "failed")).toMatchObject({ complete: false, state: "failed" });
    expect(shownDetail(cut, { text: "abcde", bytes: 5 }, "no")).toMatchObject({ complete: false, state: "wrong_size" });
    expect(shownDetail(cut, { text: "abcdef", bytes: 6 }, "no")).toEqual({ text: "abcdef", complete: true, state: "complete" });
  });

  it("never calls a text complete that is too long to show", () => {
    const text = "x".repeat(LONGEST_DETAIL + 1);
    expect(shownDetail(ask({ detail: "xx", detailBytes: text.length }), { text, bytes: text.length }, "no")).toEqual({ text: "xx", complete: false, state: "too_long" });
  });
});

describe("answers", () => {
  it("says what happened from the kind, not from the agent's label", () => {
    const options = [{ id: "1", name: "No, stop", kind: "allow_always" as const }, { id: "2", name: "Yes", kind: "reject_once" as const }];
    expect(effect("allow_always")).toBe("Allows from now on");
    expect(outcome(ask({ options, state: "answered", answer: "1" }))).toMatchObject({ words: "Allowed from now on", tone: "allowed" });
    expect(outcome(ask({ options, state: "answered", answer: "2" }))).toMatchObject({ words: "Refused", tone: "refused" });
    expect(outcome(ask({ state: "cancelled" }))).toMatchObject({ words: "Cancelled", tone: "refused" });
    expect(outcome(ask({ state: "answered", answer: "gone" }))).toMatchObject({ words: "Answered", tone: "refused" });
  });
});

describe("askTitle", () => {
  it("names the server, and asks only while it is open", () => {
    expect(askTitle("Run a command", "hetzner-1", true)).toBe("Run this command on hetzner-1?");
    expect(askTitle("Run a command", "hetzner-1", false)).toBe("Run this command on hetzner-1");
    expect(askTitle("Edit src/main.rs", "This Mac", true)).toBe("On This Mac: edit src/main.rs?");
    expect(askTitle("Go on?", undefined, true)).toBe("Go on?");
  });
});

describe("isPlain", () => {
  it("trusts only a label that says what the option does", () => {
    expect(isPlain({ id: "1", name: "Allow once", kind: "allow_once" })).toBe(true);
    expect(isPlain({ id: "1", name: "Reject", kind: "allow_once" })).toBe(false);
    expect(isPlain({ id: "1", name: "Allow once", kind: "allow_always" })).toBe(false);
    expect(isPlain({ id: "1", name: "Allow in this session", kind: "allow_always" })).toBe(false);
    expect(isPlain({ id: "1", name: "Allow in this session", kind: "allow_session" })).toBe(true);
    expect(isPlain({ id: "1", name: "Yes", kind: "allow_once" })).toBe(false);
  });
});

describe("changeParts", () => {
  it("colours a change and loses nothing", () => {
    const text = "--- a/x\n+++ b/x\n@@\n same\n-old\n-old 2\n+new\n\n";
    const parts = changeParts(text);
    expect(parts.map((p) => p.text).join("")).toBe(text);
    expect(parts.map((p) => p.sign)).toEqual(["del", "add", "same", "del", "add", "same"]);
    expect(changeParts("- not a change\n+ at all")).toHaveLength(1);
  });
});

describe("askHeight", () => {
  it("has a limit, and is smaller without buttons", () => {
    const long = ask({ detail: "line\n".repeat(5_000) });
    expect(askHeight(long, 760)).toBeLessThan(560);
    expect(askHeight(ask(), 760)).toBeLessThan(askHeight(long, 760));
    expect(askHeight({ ...long, state: "cancelled" }, 760)).toBeLessThan(askHeight(long, 760) - 200);
  });
});

describe("on a phone", () => {
  it("is only a line in the chat while it is open, because its card is above the composer", () => {
    setMetrics({ apart: true });
    expect(askHeight(ask({ detail: "line\n".repeat(5_000) }), 360)).toBe(32);
    expect(askHeight(ask({ state: "cancelled" }), 360)).toBeGreaterThan(60);
    setMetrics({ apart: false });
  });
});

describe("ClickGuard", () => {
  it("starts again when what is in it was scrolled", () => {
    const guard = new ClickGuard(0);
    guard.at([0, 0, 50, 0], 0);
    guard.again(1_000);
    expect([guard.allows(1_000 + SETTLE - 1), guard.allows(1_000 + SETTLE)]).toEqual([false, true]);
  });
  it("ignores clicks until it stood still for a while", () => {
    const guard = new ClickGuard(1_000);
    guard.at([10, 0, 50, 0], 1_000);
    expect(guard.allows(1_000 + SETTLE - 1)).toBe(false);
    expect(guard.allows(1_000 + SETTLE)).toBe(true);
    expect(guard.at([10.4, 0, 50, 0], 2_000)).toBe(false);
    expect(guard.allows(2_000)).toBe(true);
    expect(guard.at([40, 0, 80, 0], 3_000)).toBe(true);
    // Clicked before the move, handled after it.
    expect(guard.allows(2_990)).toBe(false);
    expect(guard.allows(3_000 + SETTLE)).toBe(true);
  });
});

describe("withoutSent", () => {
  it("keeps what was typed after sending", () => {
    expect(withoutSent("  go on ", "go on")).toBe("");
    expect(withoutSent("go on\nand then", "go on")).toBe("and then");
    expect(withoutSent("something else", "go on")).toBe("something else");
  });
});
