import type { CodeRef, CodeWatch, Server, Session } from "@ade/client";
import { serverOf } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import { numberName } from "./issue-lists.ts";

// What the app says about a request that ADE looks at for a session. docs/issues.md is the contract.

/** The request that a session can watch: the last one that belongs to it. */
export const requestOf = ({ items = [] }: Pick<Session, "items">): CodeRef | undefined => items.findLast(({ kind }) => kind === "change");

/** Whether an agent here may get news: somebody who reads the chat must be there for its questions. */
export const canWatch = (session: Session): boolean => session.live && !session.settled && !session.link && !session.asker && !session.schedule && requestOf(session) !== undefined;

/** How the server of the accounts calls a session: without the key of its server, and with the id of that one. */
export function placeOf(sessionId: string, servers: readonly Server[]): Pick<CodeWatch, "session" | "machine"> | undefined {
  const key = serverOf(sessionId);
  if (key === "") return { session: sessionId, machine: null };
  const machine = servers.find((server) => server.key === key)?.id;
  return machine === undefined ? undefined : { session: sessionId.slice(key.length + 1), machine };
}

export function watchOf(watches: readonly CodeWatch[], sessionId: string, servers: readonly Server[]): CodeWatch | undefined {
  const place = placeOf(sessionId, servers);
  return place && watches.find(({ session, machine }) => session === place.session && machine === place.machine);
}

/** The page of a request at its code host. */
export function requestPage({ app, address, project, number }: CodeRef): string {
  const path = project.split("/").map(encodeURIComponent).join("/");
  return `${address}/${path}/${app === "github" ? "pull" : "-/merge_requests"}/${number}`;
}

/** The line above the message box. */
export function watchWords({ item, problem, ended }: Pick<CodeWatch, "item" | "problem" | "ended">): string {
  const name = numberName(item);
  switch (ended) {
    case null: return problem === null ? `Watching ${name}` : `Watching ${name}. ${showHidden(problem).text}`;
    case "merged": return `${name} is merged`;
    case "closed": return `${name} is closed`;
    case "quiet": return `ADE stopped watching ${name}, because there was no news for 7 days`;
    case "settled": return `ADE stopped watching ${name} when this session was settled`;
    case "account": return `ADE stopped watching ${name}, because its account is not connected any more`;
    case "replaced": return `ADE stopped watching ${name}, because another request has its name now`;
    case "copied": return `ADE doesn't watch ${name} here, because its data is a copy from another place`;
    case "gone": return `ADE stopped watching ${name}, because its server doesn't know this session`;
  }
}

/** What the agent didn't get. */
export const othersWords = (count: number): string => (count === 1 ? "1 comment of other people" : `${count} comments of other people`);
