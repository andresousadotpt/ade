import { memo, useEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { client, sendPrompt } from "./app.ts";

const drafts = new Map<string, string>();

/**
 * The browser owns the text. React is not told about each key, so typing draws nothing else, and
 * accents and input methods work as in any text field.
 */
export const Composer = memo(function Composer({ sessionId }: { sessionId: string }) {
  const field = useRef<HTMLTextAreaElement>(null);
  const connected = useSyncExternalStore(client.subscribeConnected, client.isConnected);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const element = field.current!;
    element.value = drafts.get(sessionId) ?? "";
    return () => {
      if (element.value) drafts.set(sessionId, element.value);
      else drafts.delete(sessionId);
    };
  }, [sessionId]);

  const send = () => {
    const element = field.current!;
    const text = element.value.trim();
    if (!text) return;
    const sent = sendPrompt(sessionId, text);
    setFailed(!sent);
    if (sent) element.value = "";
  };
  const keyDown = (event: KeyboardEvent) => {
    // While an input method is composing, Enter accepts its suggestion.
    if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    send();
  };
  return (
    <div className="composer">
      <textarea ref={field} data-testid="composer" aria-label="Message" placeholder="Steer the agent" rows={1} spellCheck={false} onKeyDown={keyDown} />
      <div className="composer-bar">
        <span role="status">{connected ? "" : failed ? "Not sent. Reconnecting" : "Reconnecting"}</span>
        <button type="button" onClick={send}>Send</button>
      </div>
    </div>
  );
});
