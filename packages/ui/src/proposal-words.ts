import type { ProposalRow } from "@ade/client";
import { itemName, requestName } from "./issue-lists.ts";

/** What the chat says about it, on one line. */
export function proposalWords({ what, title, item, state }: ProposalRow): string {
  const name = item ? itemName(item) : "";
  const thing = what === "request" ? `${item ? requestName(item.app) : "pull request"} “${title}”` : `answer for ${name}`;
  return { waiting: `Waiting for you: the ${thing}`, sent: `You sent the ${thing}`, declined: `You did not send the ${thing}`, cancelled: `The ${thing} was not sent` }[state];
}
