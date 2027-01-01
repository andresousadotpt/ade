import { memo, useEffect, useRef, useState, useSyncExternalStore, type ClipboardEvent, type DragEvent, type KeyboardEvent } from "react";
import { useAgent } from "./agent-icon.tsx";
import { AttachButtons, Attached, useAttachments } from "./attach.tsx";
import { attach, detach, readyToSend, sayAbout } from "./attachments.ts";
import { composerIs } from "./composer-text.ts";
import { client, entry, sendPrompt } from "./core.ts";
import { withoutSent } from "./drafts.ts";
import { grow } from "./grow.ts";
import { imagesIn } from "./image-files.ts";
import { drafts } from "./kept.ts";
import { Model } from "./model.tsx";

/** The agent may not answer a stop at once. After this time the button works again. */
const STOP_AGAIN = 3_000;
const mac = navigator.userAgent.includes("Mac");

type AgentState = "no" | "idle" | "waits" | "working" | "steers";
/**
 * What the composer needs to know about its session: "no" when it is made up, or what its agent does. "steers" means that it
 * works and can read a message in between. "waits" means that the turn is over, and a value or a command is still open.
 */
function agentState(sessionId: string): AgentState {
  const session = client.sessions().find((s) => s.id === sessionId);
  if (!session?.live) return "no";
  if (session.status === "needs_you" && (session.waiting === "value" || session.waiting === "command") && client.turnEnded(sessionId)) return "waits";
  return session.status === "done" ? "idle" : session.steers ? "steers" : "working";
}

const PLACEHOLDER: Record<AgentState, string> = { no: "Steer the agent", idle: "Send a message", waits: "Send a message", working: "Write the next message", steers: "Steer the agent" };
/** When the agent reads it: what Enter and the button do, and what Enter with Cmd does. */
const SEND = {
  no: { now: "Send", other: undefined },
  idle: { now: "Send", other: undefined },
  waits: { now: "Send", other: undefined },
  steers: { now: "Send at next step", other: "Send after this turn" },
  working: { now: "Send after this turn", other: "Stop and send" },
} as const;

/**
 * The browser owns the text. React is not told about each key, so typing draws nothing else, and
 * accents and input methods work as in any text field.
 */
export const Composer = memo(function Composer({ sessionId }: { sessionId: string }) {
  const field = useRef<HTMLTextAreaElement>(null);
  const connected = useSyncExternalStore(client.subscribeConnected, client.isConnected);
  const problem = useSyncExternalStore(client.subscribeRequests, () => client.problem(sessionId));
  const agent = useSyncExternalStore(client.onFrame, () => agentState(sessionId));
  const attached = useAttachments(sessionId).all.length > 0;
  const [hasText, setHasText] = useState(false);
  const [dragged, setDragged] = useState(false);

  /** After each change of the text. React draws only when the field becomes empty or stops being so. */
  const changed = () => {
    grow(field.current!);
    setHasText(field.current!.value.trim() !== "");
  };
  useEffect(() => {
    const element = field.current!;
    element.value = drafts.get(sessionId) ?? "";
    element.dataset.session = sessionId;
    changed();
    const stop = composerIs({ sessionId, element, changed });
    return () => {
      stop();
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

  const works = agent === "working" || agent === "steers";
  const send = (other = false) => {
    const text = field.current!.value.trim();
    const ready = readyToSend(sessionId);
    if (client.isSending(sessionId) || (!text && !attached)) return;
    if ("problem" in ready) return sayAbout(sessionId, ready.problem);
    const { images, keys } = ready;
    const when = agent === "steers" && !other ? "next_step" : "after_turn";
    // The text stays until the server has it, so a refused message is never lost.
    void sendPrompt(sessionId, text, { images, ...(works ? { when, now: agent === "working" && other } : {}) }, works).then(({ ok }) => {
      if (!ok) return;
      detach(sessionId, keys);
      const element = field.current;
      if (element?.dataset.session === sessionId) {
        element.value = withoutSent(element.value, text);
        changed();
      } else drafts.set(sessionId, withoutSent(drafts.get(sessionId) ?? "", text));
    });
  };
  const keyDown = (event: KeyboardEvent) => {
    // While an input method is composing, Enter accepts its suggestion. A phone's keyboard has no Shift+Enter.
    if (entry.phone || event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    send(mac ? event.metaKey : event.ctrlKey);
  };

  const live = agent !== "no";
  const paste = (event: ClipboardEvent) => {
    const files = live ? imagesIn(event.clipboardData) : [];
    if (files.length === 0) return;
    event.preventDefault();
    attach(sessionId, files);
  };
  const drag = (event: DragEvent) => {
    if (!live || !event.dataTransfer.types.includes("Files")) return;
    event.preventDefault();
    setDragged(event.type === "dragover");
    if (event.type === "drop") attach(sessionId, [...event.dataTransfer.files]);
  };
  const full = hasText || attached;
  const words = SEND[agent];
  return (
    <div className="composer" data-dragged={dragged || undefined} onDragOver={drag} onDragLeave={drag} onDrop={drag}>
      {live && <Blind sessionId={sessionId} />}
      <textarea
        ref={field} data-testid="composer" aria-label="Message" placeholder={PLACEHOLDER[agent]} rows={1} spellCheck={entry.phone} onKeyDown={keyDown} onPaste={paste}
        onInput={changed}
      />
      <div className="composer-bar">
        {!entry.phone && live && <Model sessionId={sessionId} />}
        <span role="status">{problem || (connected || entry.phone ? "" : "Reconnecting")}</span>
        {live && <AttachButtons draft={sessionId} />}
        {(works || agent === "waits") && <Stop key={sessionId} sessionId={sessionId} connected={connected} />}
        {(!works || full) && (
          <button
            type="button" className={full ? "primary" : "secondary nothing"} data-testid="send" onClick={() => send()}
            title={words.other && !entry.phone ? `${words.now}: Enter\n${words.other}: ${mac ? "⌘" : "Ctrl+"}Enter` : undefined}
          >
            {words.now}
          </button>
        )}
      </div>
    </div>
  );
});

function Blind({ sessionId }: { sessionId: string }) {
  const session = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId));
  const agent = useAgent(session?.agent);
  return <Attached draft={sessionId} blind={session?.seesImages === false ? (agent?.name ?? session.agent) : undefined} />;
}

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
