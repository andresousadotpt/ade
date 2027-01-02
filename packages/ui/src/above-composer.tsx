import type { Waiting } from "@ade/client";
import { memo, useState, useSyncExternalStore } from "react";
import { asidesOf, bringBack, dropAside, subscribeAsides } from "./aside.ts";
import { useAttachments } from "./attach.tsx";
import { putBack } from "./composer-text.ts";
import { client, entry, list, useConnected } from "./core.ts";
import { Exposed } from "./exposed.tsx";
import { outsideWords } from "./outside-text.ts";
import { HelperStrip } from "./helper-strip.tsx";
import { LimitStrip } from "./limit-strip.tsx";
import { PermissionStrip } from "./permission-strip.tsx";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { countOf } from "./image-comments.ts";
import { SnoozeStrip } from "./snooze.tsx";
import { ScheduleStrip } from "./schedule-strip.tsx";
import { PlanLine } from "./plan.tsx";

/** Rows before "3 more". */
const SHOWN = 2;

/** Between the chat and the composer: secrets in changed files, where the agent is in its plan, and the messages that wait for it. */
export const AboveComposer = memo(function AboveComposer({ sessionId }: { sessionId: string }) {
  return (
    <div className="above-composer">
      <Exposed key={`exposed-${sessionId}`} sessionId={sessionId} />
      <HelperStrip key={`helpers-${sessionId}`} sessionId={sessionId} />
      <ScheduleStrip key={`schedule-${sessionId}`} sessionId={sessionId} />
      <PermissionStrip key={`permission-${sessionId}`} sessionId={sessionId} />
      <SnoozeStrip key={`snooze-${sessionId}`} sessionId={sessionId} />
      <LimitStrip key={`limit-${sessionId}`} sessionId={sessionId} />
      {entry.watchStrip?.(sessionId)}
      <PlanLine key={`plan-${sessionId}`} sessionId={sessionId} />
      <WaitingMessages key={`waiting-${sessionId}`} sessionId={sessionId} />
      <PutAside key={`aside-${sessionId}`} sessionId={sessionId} />
    </div>
  );
});

/** The server only says that nothing goes on by itself. The last rows of the chat say why. */
function whyPaused(sessionId: string): string {
  const { view } = list.getRange();
  const last = view?.id === sessionId ? view.state.row(view.state.rowCount - 1) : undefined;
  return last?.type === "notice" && last.text !== "Stopped" ? "Paused because something went wrong" : "Paused because you stopped";
}

function WaitingMessages({ sessionId }: { sessionId: string }) {
  const { paused, messages } = useSyncExternalStore(client.subscribeRequests, () => client.waiting(sessionId));
  const connected = useConnected(sessionId);
  const steers = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.steers === true);
  const [all, setAll] = useState(false);
  if (messages.length === 0) return null;
  const more = messages.length - SHOWN;
  const edit = (id: string) => void client.takeWaiting(sessionId, id).then((message) => message && putBack(sessionId, message));
  return (
    <section className="waiting-messages" aria-label="Messages that wait" data-paused={paused}>
      <ol>
        {(all ? messages : messages.slice(0, SHOWN)).map((message, i) => {
          const words = { Edit: () => edit(message.id), Remove: () => client.removeWaiting(sessionId, message.id) };
          return (
            <li key={message.id} data-testid="waiting">
              <Icon name={message.from ? "bot" : "clock"} />
              <span className="waiting-text cut">{textOf(message)}</span>
              <span className="since">{paused ? whyPaused(sessionId) : message.when === "next_step" && steers ? "Reads this at the next step" : "Reads this when the turn ends"}</span>
              <span className="waiting-buttons">
                {/* What ADE or other people wrote is not for the composer. */}
                {!message.from && !message.outside && <button type="button" className="icon-button" data-testid="waiting-edit" aria-label="Edit" title="Edit" disabled={!connected} onClick={words.Edit}><Icon name="edit" size={14} /></button>}
                <button type="button" className="icon-button" data-testid="waiting-remove" aria-label="Remove" title="Remove" disabled={!connected} onClick={words.Remove}><Icon name="close" size={14} /></button>
                {paused ? i === 0 && <button type="button" className="secondary" data-testid="waiting-now" disabled={!connected} onClick={() => client.resumeWaiting(sessionId)}>Send</button>
                  : !(steers && message.when === "next_step") && (
                    <button type="button" className="secondary" data-testid="waiting-now" title={steers ? "The agent reads it at the next step" : "Stops the agent, and then sends this"} disabled={!connected} onClick={() => client.sendWaitingNow(sessionId, message.id)}>Send now</button>
                  )}
              </span>
            </li>
          );
        })}
      </ol>
      {more > 0 && <button type="button" className="waiting-more" aria-expanded={all} onClick={() => setAll(!all)}>{all ? "Show less" : `${more} more`}</button>}
    </section>
  );
}

const back = navigator.userAgent.includes("Mac") ? "⌘S" : "Ctrl+S";
/** What the user put away from the message box: the one that comes back first. */
function PutAside({ sessionId }: { sessionId: string }) {
  const all = useSyncExternalStore(subscribeAsides, () => asidesOf(sessionId));
  const last = all.at(-1);
  const images = useAttachments(last?.place ?? "aside").all.length;
  if (!last) return null;
  return (
    <section className="waiting-messages" data-testid="aside" aria-label="Put aside">
      <ol>
        <li>
          <Icon name="bookmark" />
          <span className="waiting-text cut">{showHidden([last.message.text.replace(/\s+/g, " ").trim(), picturesOf(images)].filter(Boolean).join(", ")).text}</span>
          <span className="since">{all.length === 1 ? "Put aside" : `The last of ${all.length} put aside`}</span>
          <span className="waiting-buttons">
            <button type="button" className="icon-button" data-testid="aside-remove" aria-label="Remove" title="Remove" onClick={() => dropAside(sessionId, last)}><Icon name="close" size={14} /></button>
            <button type="button" className="secondary" data-testid="aside-back" title={`Puts it back into the message box. In an empty one, ${back} does it, too`} onClick={() => bringBack(sessionId)}>Bring back</button>
          </span>
        </li>
      </ol>
    </section>
  );
}

const picturesOf = (count: number): string => (count === 0 ? "" : count === 1 ? "1 image" : `${count} images`);
function textOf({ text, images, comments = [], outside }: Waiting): string {
  const pictures = picturesOf(images.length);
  return showHidden([text.replace(/\s+/g, " ").trim(), pictures, comments.length > 0 && countOf(comments.length), outside && `with ${outsideWords(outside)}`].filter(Boolean).join(", ")).text;
}
