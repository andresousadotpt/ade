import type { Fleet, Session } from "@ade/client";
import type { Shell } from "./bench.ts";
import { showHidden } from "./hidden-characters.ts";

// Tells the shell when a session starts to need the user, or finishes. The shell decides if it shows that.

const KEY = "ade:notifications";
export const notificationsOn = (): boolean => localStorage.getItem(KEY) !== "off";
export const setNotifications = (on: boolean): void => localStorage.setItem(KEY, on ? "on" : "off");

type State = "approval" | "question" | "value" | "command" | "proposal" | "done" | "left";

/** What is new since the last look. Nothing for a session that was not known, such as all of them at the start. */
export function newsOf(before: Session | undefined, after: Session): State | undefined {
  if (!before || after.settled || after.status === "running") return undefined;
  // Only the agent that asked needs to know that a helper has ended.
  if (after.status === "done" && (after.asker || after.link?.helper)) return undefined;
  // Nobody can answer while a schedule works. What it found is news when its run is over.
  if (after.schedule && !after.schedule.over) return undefined;
  const isOver = after.schedule?.over === true && before.schedule?.over === false;
  if (isOver && after.status === "done") return after.schedule!.waits ? "left" : "done";
  const state = after.status === "done" ? "done" : after.waiting;
  // A turn can start and end between two looks. Only the time shows that.
  const same = before.status === after.status && before.statusAt === after.statusAt && before.waiting === after.waiting;
  return same || state === null ? undefined : state;
}

export function watchForNotices(client: Pick<Fleet, "sessions" | "onSessionNews">, { notify }: Pick<Shell, "notify">): void {
  let known = new Map<string, Session>();
  client.onSessionNews(() => {
    const sessions = client.sessions();
    for (const session of sessions) {
      const before = known.get(session.id);
      const state = before === session ? undefined : newsOf(before, session);
      if (state && notificationsOn()) notify({ sessionId: session.id, title: showHidden(session.title).text, state });
    }
    known = new Map(sessions.map((session) => [session.id, session]));
  });
}
