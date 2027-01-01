import { memo, useEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { client, entry, sendPrompt } from "./core.ts";
import { withoutSent } from "./drafts.ts";
import { grow } from "./grow.ts";
import { drafts } from "./kept.ts";
import { Model } from "./model.tsx";

/** The agent may not answer a stop at once. After this time the button works again. */
const STOP_AGAIN = 3_000;

/** What the composer needs to know about its session: "no" when it is made up, or what its agent does. */
function agentState(sessionId: string): "no" | "idle" | "working" {
  const session = client.sessions().find((s) => s.id === sessionId);
  if (!session?.live) return "no";
  return session.status === "done" ? "idle" : "working";
}

const PLACEHOLDER = { no: "Steer the agent", idle: "Send a message", working: "The agent is working. Write the next message" };

/**
 * The browser owns the text. React is not told about each key, so typing draws nothing else, and
 * accents and input methods work as in any text field.
 */
export const Composer = memo(function Composer({ sessionId }: { sessionId: string }) {
  const field = useRef<HTMLTextAreaElement>(null);
  const connected = useSyncExternalStore(client.subscribeConnected, client.isConnected);
  const problem = useSyncExternalStore(client.subscribeRequests, () => client.problem(sessionId));
  const agent = useSyncExternalStore(client.subscribeSessions, () => agentState(sessionId));

  useEffect(() => {
    const element = field.current!;
    element.value = drafts.get(sessionId) ?? "";
    element.dataset.session = sessionId;
    grow(element);
    return () => {
      if (element.value) drafts.set(sessionId, element.value);
      else drafts.delete(sessionId);
    };
  }, [sessionId]);

  useEffect(() => {
    // Another width gives the text other lines.
    const again = () => grow(field.current!);
    window.addEventListener("resize", again);
    return () => window.removeEventListener("resize", again);
  }, []);

  const send = () => {
    const text = field.current!.value.trim();
    if (!text || client.isSending(sessionId)) return;
    // The text stays until the server has it, so a refused message is never lost.
    void sendPrompt(sessionId, text).then(({ ok }) => {
      if (!ok) return;
      const element = field.current;
      if (element?.dataset.session === sessionId) {
        element.value = withoutSent(element.value, text);
        grow(element);
      } else drafts.set(sessionId, withoutSent(drafts.get(sessionId) ?? "", text));
    });
  };
  const keyDown = (event: KeyboardEvent) => {
    // While an input method is composing, Enter accepts its suggestion. A phone's keyboard has no Shift+Enter.
    if (entry.phone || event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    send();
  };
  return (
    <div className="composer">
      <textarea
        ref={field} data-testid="composer" aria-label="Message" placeholder={PLACEHOLDER[agent]} rows={1} spellCheck={entry.phone} onKeyDown={keyDown}
        onInput={(event) => grow(event.currentTarget)}
      />
      <div className="composer-bar">
        {!entry.phone && agent !== "no" && <Model sessionId={sessionId} />}
        <span role="status">{problem || (connected || entry.phone ? "" : "Reconnecting")}</span>
        {agent === "working" && <Stop key={sessionId} sessionId={sessionId} connected={connected} />}
        {/* While the agent works, the server takes no message, and the mockups show only Stop. */}
        {(entry.phone || agent !== "working") && <button type="button" className={entry.phone ? "secondary" : "primary"} data-testid="send" onClick={send}>Send</button>}
      </div>
    </div>
  );
});

function Stop({ sessionId, connected }: { sessionId: string; connected: boolean }) {
  const [stopping, setStopping] = useState(false);
  useEffect(() => {
    if (!stopping) return;
    const timer = setTimeout(() => setStopping(false), STOP_AGAIN);
    return () => clearTimeout(timer);
  }, [stopping]);
  return (
    <button type="button" className="secondary" data-testid="stop" disabled={!connected || stopping} onClick={() => setStopping(client.stopTurn(sessionId))}>
      {stopping ? "Stopping" : "Stop"}
    </button>
  );
}
