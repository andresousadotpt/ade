import type { ProposalRow, Session } from "@ade/client";
import { itemName, requestName } from "./issue-lists.ts";

/** What the button says that sends the work of a session. ADE knows the app only from what belongs to the session. */
export function requestWords({ items = [] }: Session): string {
  if (items.some(({ kind }) => kind === "change")) return "Push";
  return items.at(-1)?.app === "gitlab" ? "Create merge request" : "Create pull request";
}

/** The same where there is less room. */
export const shortRequestWords = (session: Session): string => ({ "Create merge request": "Create MR", "Create pull request": "Create PR" })[requestWords(session)] ?? requestWords(session);

/** What the chat says about it, on one line. */
export function proposalWords({ what, title, item, state }: ProposalRow): string {
  const name = item ? itemName(item) : "";
  const thing = what === "request" ? `${item ? requestName(item.app) : "pull request"} “${title}”` : `answer for ${name}`;
  return { waiting: `Waiting for you: the ${thing}`, sent: `You sent the ${thing}`, declined: `You did not send the ${thing}`, cancelled: `The ${thing} was not sent` }[state];
}
