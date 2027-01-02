import { CodeError, type CodeAbout, type CodeAccount, type CodeHostKind } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";

// What the app says about accounts at GitHub and GitLab. See docs/apps.md and docs/github-gitlab.md.

const DAY = 24 * 60 * 60 * 1_000;
/** So many days before its end, an account asks for a new token. */
const SOON = 7;

export const hostName = (kind: CodeHostKind): string => (kind === "github" ? "GitHub" : "GitLab");
export const programName = (kind: CodeHostKind): string => (kind === "github" ? "gh" : "glab");
/** What the user calls it, or its login. */
export const accountName = ({ givenName, login }: CodeAccount): string => givenName ?? login;
/** "GitHub as octo-dev" */
export const asWhom = (account: CodeAccount): string => `${hostName(account.kind)} as ${showHidden(accountName(account)).text}`;
/** "github.com", or "git.acme.dev/gitlab" */
export const place = (address: string): string => address.replace(/^https?:\/\//, "");
/** What someone types for an address, often without its beginning. */
export const wholeAddress = (typed: string): string => {
  const text = typed.trim();
  return text === "" || /^[a-z]+:\/\//i.test(text) ? text : `https://${text}`;
};

/** In the user's language, such as "31 March 2027". GitLab gives a day without a time, and that is one of UTC. */
const dayWords = (at: number, kind: CodeHostKind, language?: string): string => new Date(at).toLocaleDateString(language, { day: "numeric", month: "long", year: "numeric", ...(kind === "gitlab" ? { timeZone: "UTC" } : {}) });
const timeWords = (at: number, language?: string): string => new Date(at).toLocaleTimeString(language, { hour: "2-digit", minute: "2-digit" });

/** Whether the row offers a new token. */
export const needsToken = ({ how, state, endsAt }: CodeAccount, now: number): boolean => how === "token" && (state === "ended" || (endsAt !== null && endsAt - now < SOON * DAY));

export function stateWords(account: CodeAccount, now: number, language?: string): { words: string; tone: "allowed" | "info" | "needs_you" } {
  const { state, endsAt, limitedUntil } = account;
  if (state === "ended") return { words: "Ended", tone: "needs_you" };
  if (limitedUntil !== null && limitedUntil > now) return { words: `Waits until ${timeWords(limitedUntil, language)}`, tone: "info" };
  if (!needsToken(account, now)) return { words: "Connected", tone: "allowed" };
  const days = Math.floor((endsAt! - now) / DAY);
  return { words: endsAt! <= now ? "Ended" : days < 1 ? "Ends today" : days === 1 ? "Ends in 1 day" : `Ends in ${days} days`, tone: "needs_you" };
}

/** It waits for the user: for a new token, or a sign-in. */
export const needsYou = (account: CodeAccount, now: number): boolean => needsToken(account, now) || account.state === "ended";

/** One line for all accounts of an app. Nothing when there are none. */
export function appState(accounts: CodeAccount[], now: number): { words: string; tone: "allowed" | "info" | "needs_you" } | undefined {
  if (accounts.length === 0) return undefined;
  const waiting = accounts.filter((account) => needsYou(account, now));
  const only = accounts.length === 1 ? accounts[0]! : waiting.length === 1 ? waiting[0]! : undefined;
  if (waiting.length > 0) return { words: only ? `${accountName(only)}: ${stateWords(only, now).words.toLowerCase()}` : `${waiting.length} accounts need you`, tone: "needs_you" };
  return { words: only ? accountName(only) : `${accounts.length} accounts`, tone: "allowed" };
}

/** What went wrong, with the name of the app. */
export function problemWords(error: unknown, kind: CodeHostKind): string {
  const name = hostName(kind);
  const words = error instanceof CodeError ? {
    ended: `${name} refused this sign-in`,
    no_rights: `${name} doesn't allow this`,
    limited: `${name} asked ADE to wait`,
    unreachable: `${name} gives no answer`,
  }[error.code as string] : undefined;
  return words ?? (error instanceof TypeError ? "The server did not answer" : (error as Error).message);
}

const MORE: Record<CodeHostKind, Record<string, string>> = {
  github: {
    repo: "read and change all your repositories, also push and merge",
    public_repo: "push to public repositories",
    workflow: "change the workflows of GitHub Actions",
    delete_repo: "delete repositories",
    gist: "change your gists",
  },
  gitlab: {
    api: "do everything that you can do there",
    sudo: "act as any other user",
    admin_mode: "act as an administrator",
    write_repository: "push to your projects",
  },
};
/** These can only read, or say nothing by themselves. */
const isReading = (kind: CodeHostKind, right: string): boolean => (kind === "github" ? right.startsWith("read:") || right === "user:email" : right.startsWith("read_") || ["openid", "profile", "email"].includes(right));

/**
 * What a sign-in may do. `more`: what goes beyond reading, with words where ADE knows them. An unknown right counts as
 * one of those. Nothing at all: GitHub or GitLab doesn't say.
 */
export function rightsWords(kind: CodeHostKind, rights: string[] | null): { reads: string[]; more: { right: string; words?: string }[] } | undefined {
  if (rights === null) return undefined;
  // It only says that a list of single rights follows.
  if (rights.length === 1 && rights[0] === "granular") return undefined;
  rights = rights.filter((right) => right !== "granular");
  const reads = rights.filter((right) => isReading(kind, right));
  const more = rights.filter((right) => !isReading(kind, right)).map((right) => ({ right, ...(Object.hasOwn(MORE[kind], right) ? { words: MORE[kind][right]! } : {}) }));
  return { reads, more };
}

/** When a token ends. Nobody says "never" for sure, apart from GitLab about a token. */
export function endWords({ endsAt, rights }: CodeAbout, kind: CodeHostKind, language?: string): string {
  if (endsAt !== null) return `Ends on ${dayWords(endsAt, kind, language)}`;
  return kind === "gitlab" && rights !== null ? "It never ends" : `${hostName(kind)} says no day on which it ends`;
}

/** The page that makes a token, with the rights for reading where it can fill them in. */
export function newTokenPage(kind: CodeHostKind, address: string): string {
  if (kind === "github") return `${address}/settings/personal-access-tokens/new?name=ADE&expires_in=90&issues=read&pull_requests=read&actions=read&statuses=read`;
  return `${address}/-/user_settings/personal_access_tokens?name=ADE&scopes=read_api`;
}
/** What to change on that page for more than reading. */
export const writeWords = (kind: CodeHostKind): string => `The page is filled in for reading. To create ${kind === "github" ? "pull requests and write comments from ADE too, give it Read and write for Issues and Pull requests there" : "merge requests and write comments from ADE too, choose api there. That is everything that you can do"}.`;
/** The page where the user can delete one. */
export const tokensPage = (kind: CodeHostKind, address: string): string => (kind === "github" ? `${address}/settings/tokens` : `${address}/-/user_settings/personal_access_tokens`);
