import { client, entry } from "./core.ts";

// On a phone, the field for messages is also where the user types an answer of their own to an open question, and what
// the agent should do instead of what it asks for. This knows which of them it is now.

/** The card of a question, while its field takes words of the user. */
type Taker = { sessionId: string; key: string; take: (text: string) => void };
let taker: Taker | undefined;

/** Who shows `aimNow` looks at each frame. */
export function takesOwn(next: Taker): () => void {
  taker = next;
  client.requestFrame();
  return () => {
    if (taker !== next) return;
    taker = undefined;
    client.requestFrame();
  };
}
export const giveOwn = (key: string, text: string): void => { if (taker?.key === key) taker.take(text); };

/**
 * What the text in the field is for. "" is a message. A question has the key of its card, and an approval "no:" and its
 * row. Words that somebody began to type before one of them came are still a message.
 */
export function aimNow(sessionId: string): string {
  if (!entry.phone) return "";
  const ask = client.ask(sessionId);
  const card = client.card(sessionId);
  if (ask && !(card && card.index < ask.index)) return refusal(sessionId) === undefined || !client.canAnswer(sessionId) ? "" : `no:${ask.id}`;
  return taker?.sessionId === sessionId ? taker.key : "";
}
export const isInstead = (aim: string): boolean => aim.startsWith("no:");

/** Refuses the open approval this one time. */
const refusal = (sessionId: string) => client.ask(sessionId)?.options.find(({ kind }) => kind === "reject_once");
export function refuse(sessionId: string, aim: string): void {
  const [ask, option] = [client.ask(sessionId), refusal(sessionId)];
  if (ask && option && aim === `no:${ask.id}`) client.answer(sessionId, ask.id, option.id);
}
