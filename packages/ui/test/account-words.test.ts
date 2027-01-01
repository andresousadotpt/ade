import { CodeError, type CodeAccount } from "@ade/client";
import { describe, expect, it } from "vitest";
import { appState, endWords, needsToken, newTokenPage, place, problemWords, rightsWords, stateWords, tokensPage, wholeAddress } from "../src/account-words.ts";

const NOW = Date.UTC(2030, 0, 1, 12);
const DAY = 86_400_000;
const account = (more: Partial<CodeAccount> = {}): CodeAccount => ({
  id: "a", kind: "github", address: "https://github.com", login: "octo-dev", name: "Octo Dev", givenName: null, how: "token", rights: [], endsAt: null, state: "ok", limitedUntil: null, certificate: false, addedAt: NOW, ...more,
});

describe("accounts of apps", () => {
  it("says how an account is, and when it needs a new token", () => {
    const all: [Partial<CodeAccount>, string, boolean][] = [
      [{}, "Connected", false],
      [{ endsAt: NOW + 8 * DAY }, "Connected", false],
      [{ endsAt: NOW + 5 * DAY + 1 }, "Ends in 5 days", true],
      [{ endsAt: NOW + DAY }, "Ends in 1 day", true],
      [{ endsAt: NOW + 1 }, "Ends today", true],
      [{ endsAt: NOW - 1 }, "Ended", true],
      [{ state: "ended" }, "Ended", true],
      [{ state: "ended", how: "program" }, "Ended", false],
      // The program renews it by itself.
      [{ endsAt: NOW + DAY, how: "program" }, "Connected", false],
      [{ limitedUntil: NOW - 1 }, "Connected", false],
    ];
    for (const [more, words, needs] of all) {
      expect(stateWords(account(more), NOW).words, JSON.stringify(more)).toBe(words);
      expect(needsToken(account(more), NOW), JSON.stringify(more)).toBe(needs);
    }
    expect(stateWords(account({ limitedUntil: NOW + 60_000 }), NOW, "en-GB").words).toMatch(/^Waits until \d\d:\d\d$/);
  });

  it("warns of every right that is more than reading, also of one that it doesn't know", () => {
    expect(rightsWords("github", null)).toBeUndefined();
    expect(rightsWords("github", ["read:org", "user:email", "repo", "made:up"])).toEqual({
      reads: ["read:org", "user:email"], more: [{ right: "repo", words: "read and change all your repositories, also push and merge" }, { right: "made:up" }],
    });
    expect(rightsWords("gitlab", ["granular"])).toBeUndefined();
    expect(rightsWords("gitlab", ["read_api", "granular", "read_job", "api", "update_job", "toString"])?.more.map(({ right }) => right)).toEqual(["api", "update_job", "toString"]);
    expect(rightsWords("gitlab", ["toString"])?.more[0]?.words).toBeUndefined();
  });

  it("says when a token ends, and never more than it knows", () => {
    expect(endWords(account({ kind: "gitlab", endsAt: Date.UTC(2027, 2, 31) }), "gitlab", "en-GB")).toBe("Ends on 31 March 2027");
    expect(endWords(account({ rights: ["read_api"] }), "gitlab")).toBe("It never ends");
    expect(endWords(account({ rights: null }), "gitlab")).toBe("GitLab says no day on which it ends");
    expect(endWords(account(), "github")).toBe("GitHub says no day on which it ends");
  });

  it("makes addresses that the app may open", () => {
    expect(wholeAddress(" git.acme.dev ")).toBe("https://git.acme.dev");
    expect(wholeAddress("http://git.acme.dev")).toBe("http://git.acme.dev");
    expect(wholeAddress(" ")).toBe("");
    expect(place("https://acme.dev/gitlab")).toBe("acme.dev/gitlab");
    for (const page of [newTokenPage("github", "https://github.com"), tokensPage("github", "https://github.com"), newTokenPage("gitlab", "https://acme.dev/gitlab"), tokensPage("gitlab", "https://acme.dev/gitlab")]) expect(new URL(page).href).toBe(page);
  });

  it("says in one line how all accounts of an app are", () => {
    const ended = account({ state: "ended", givenName: "Work" });
    expect(appState([], NOW)).toBeUndefined();
    expect(appState([account()], NOW)).toEqual({ words: "octo-dev", tone: "allowed" });
    expect(appState([account({ givenName: "Work" })], NOW)?.words).toBe("Work");
    expect(appState([account(), account()], NOW)?.words).toBe("2 accounts");
    expect(appState([account(), ended], NOW)).toEqual({ words: "Work: ended", tone: "needs_you" });
    expect(appState([account(), ended, ended], NOW)?.words).toBe("2 accounts need you");
    expect(appState([account({ state: "ended", how: "program" })], NOW)?.tone).toBe("needs_you");
  });

  it("names the app when something goes wrong", () => {
    expect(problemWords(new CodeError("The code host refused this sign-in", "ended"), "gitlab")).toBe("GitLab refused this sign-in");
    expect(problemWords(new CodeError("no certificate", "certificate"), "gitlab")).toBe("no certificate");
    expect(problemWords(new Error("There is room for 20 accounts"), "github")).toBe("There is room for 20 accounts");
  });
});
