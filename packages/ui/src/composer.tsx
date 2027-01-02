import { serverOf, type Session } from "@ade/client";
import { memo, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ClipboardEvent, type DragEvent, type KeyboardEvent } from "react";
import { useAgent } from "./agent-icon.tsx";
import { AttachButtons, Attached, useAttachments } from "./attach.tsx";
import { bringBack, putAside } from "./aside.ts";
import { attach, detach, readyToSend, sayAbout, type Ready } from "./attachments.ts";
import { Chips, chipStore } from "./chips.tsx";
import { chipsIn, GAP, NOTHING, toField, toSend } from "./chosen.ts";
import { composerIs } from "./composer-text.ts";
import { awayWords } from "./server-words.ts";
import { client, entry, sendPrompt, serverByKey, useConnected, useServer } from "./core.ts";
import { withoutSent } from "./drafts.ts";
import { Earlier } from "./earlier.ts";
import { grow } from "./grow.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { imagesIn } from "./image-files.ts";
import { chosen, chosenIn, drafts, keepChosen } from "./kept.ts";
import { checkKeys } from "./key-check.ts";
import { Model } from "./model.tsx";
import { nameItems } from "./names.ts";
import { aimNow, giveOwn, isInstead, refuse } from "./own-answer.ts";
import { chipBefore, choose, Suggestions, type FieldText, type Item } from "./suggest.ts";
import { SuggestionList } from "./suggestions.tsx";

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
  if (session.status === "needs_you" && client.turnEnded(sessionId)) {
    // Nobody waits for the answer to a proposal, so there is nothing to stop.
    if (session.waiting === "proposal") return "idle";
    if (session.waiting === "value" || session.waiting === "command") return "waits";
  }
  return session.status === "done" ? "idle" : session.steers ? "steers" : "working";
}

const PLACEHOLDER: Record<AgentState, string> = { no: "Steer the agent", idle: "Ask anything", waits: "Ask anything", working: "Write the next message", steers: "Steer the agent" };
/** On a phone, the field says what it is for: an own answer, other work than what waits for a yes, or changes of what was done. */
function phoneWords(aim: string, agent: AgentState, changed: boolean): string {
  if (isInstead(aim)) return "Tell it what to do instead";
  if (aim !== "") return "Or type your own answer";
  return agent === "idle" && changed ? "Ask for changes" : PLACEHOLDER[agent];
}
/** When the agent reads it: what Enter and the button do, and what Enter with Cmd does. */
const SEND = {
  no: { now: "Send", other: undefined },
  idle: { now: "Send", other: undefined },
  waits: { now: "Send", other: undefined },
  steers: { now: "Send at next step", other: "Send after this turn" },
  working: { now: "Send after this turn", other: "Stop and send" },
} as const;

const sessionOf = (sessionId: string) => client.sessions().find((s) => s.id === sessionId);
const textIn = ({ value, selectionStart, selectionEnd }: HTMLTextAreaElement): FieldText => ({ text: value, start: selectionStart, end: selectionEnd });
const suggestionsOf = (sessionId: string) => new Suggestions({
  commands: () => client.commands(sessionId),
  names: () => nameItems(client.names(sessionId), serverByKey(serverOf(sessionId)), client.servers()),
  find: (query, signal) => (sessionOf(sessionId)?.folder ? client.find(sessionId, query, signal) : Promise.resolve({ paths: [] })),
});
/** As if it was typed, so that the browser can undo it. */
function typeOver(element: HTMLTextAreaElement, start: number, end: number, text: string): void {
  element.focus();
  element.setSelectionRange(start, end);
  document.execCommand(text === "" ? "delete" : "insertText", false, text);
}

/** What was copied last from a field with chips. Anywhere else, the clipboard has the whole paths. */
let copied: { sessionId: string; text: string; message: ReturnType<typeof toSend> } | undefined;

/**
 * The browser owns the text. React is not told about each key, so typing draws nothing else, and
 * accents and input methods work as in any text field.
 */
export const Composer = memo(function Composer({ sessionId }: { sessionId: string }) {
  const link = useSyncExternalStore(client.subscribeSessions, () => sessionOf(sessionId)?.link);
  return link ? <Linked sessionId={sessionId} link={link} /> : <Field sessionId={sessionId} />;
});

/** Agents of another server use this session. Nobody in it reads what one would write. */
function Linked({ sessionId, link }: { sessionId: string; link: NonNullable<Session["link"]> }) {
  const connected = useConnected(sessionId);
  const server = useServer(sessionId);
  const works = useSyncExternalStore(client.subscribeSessions, () => sessionOf(sessionId)?.status !== "done");
  const problem = useSyncExternalStore(client.subscribeRequests, () => client.problem(sessionId));
  return (
    <div className="composer linked" data-testid="linked">
      <Icon name="link" />
      <p>{link.helper ? `This agent works for one on ${showHidden(link.name).text}, in its session` : `Agents on ${showHidden(link.name).text} work here, for the session`} <b>{showHidden(link.title).text}</b>. <span role="status">{problem || (connected || entry.phone ? "" : awayWords(server))}</span></p>
      {works && <Stop key={sessionId} sessionId={sessionId} connected={connected} />}
    </div>
  );
}

function Field({ sessionId }: { sessionId: string }) {
  const field = useRef<HTMLTextAreaElement>(null);
  const chips = useMemo(() => chipStore(), [sessionId]);
  const suggestions = useMemo(() => suggestionsOf(sessionId), [sessionId]);
  const earlier = useMemo(() => new Earlier((before) => client.written(sessionId, before)), [sessionId]);
  /** The text that the up key brought last. */
  const brought = useRef<string>(undefined);
  const connected = useConnected(sessionId);
  const server = useServer(sessionId);
  const problem = useSyncExternalStore(client.subscribeRequests, () => client.problem(sessionId));
  const agent = useSyncExternalStore(client.onFrame, () => agentState(sessionId));
  const project = useSyncExternalStore(client.subscribeSessions, () => sessionOf(sessionId)?.project ?? "");
  const attached = useAttachments(sessionId).all.length > 0;
  const [hasText, setHasText] = useState(false);
  const [dragged, setDragged] = useState(false);
  const aim = useSyncExternalStore(client.onFrame, () => aimNow(sessionId));
  /** What the text was for when somebody began to type it. What waits now can be something that they have not seen. */
  const meant = useRef<string>(undefined);
  const changes = useSyncExternalStore(client.subscribeSessions, () => (sessionOf(sessionId)?.changes?.files ?? 0) > 0);

  /** After each change of the text. React draws only when the field becomes empty or stops being so. */
  const changed = () => {
    const element = field.current!;
    grow(element);
    const filled = element.value.trim() !== "";
    meant.current = filled ? (meant.current ?? aimNow(sessionId)) : undefined;
    setHasText(filled);
    chips.draw(element, chipsIn(element.value, chosenIn(sessionId)));
    suggest();
  };
  /** Also when only the cursor moved. */
  const suggest = () => {
    const element = field.current!;
    if (document.activeElement !== element) return;
    suggestions.update(textIn(element), chipsIn(element.value, chosenIn(sessionId)));
    if (suggestions.isFor("file")) void client.loadNames(sessionId);
  };
  useEffect(() => {
    const element = field.current!;
    element.value = drafts.get(sessionId) ?? "";
    element.dataset.session = sessionId;
    meant.current = element.value.trim() === "" ? undefined : "";
    brought.current = undefined;
    changed();
    const stop = composerIs({ sessionId, element, changed });
    return () => {
      stop();
      suggestions.leave();
      if (element.value) drafts.set(sessionId, element.value);
      else drafts.delete(sessionId);
    };
  }, [sessionId]);

  useEffect(() => {
    // Another width gives the text other lines.
    const again = () => {
      const element = field.current!;
      grow(element);
      chips.draw(element, chipsIn(element.value, chosenIn(sessionId)));
    };
    window.addEventListener("resize", again);
    return () => window.removeEventListener("resize", again);
  }, [sessionId]);

  useEffect(() => {
    if (connected && !client.commands(sessionId)) void client.loadCommands(sessionId);
  }, [sessionId, connected]);
  useEffect(() => {
    let [commands, names] = [client.commands(sessionId), client.names(sessionId)];
    return client.subscribeRequests(() => {
      const now = [client.commands(sessionId), client.names(sessionId)] as const;
      if (now[0] !== commands || now[1] !== names) suggestions.refresh();
      [commands, names] = now;
    });
  }, [sessionId, suggestions]);
  useEffect(() => {
    // One Backspace takes a whole chip. The keyboards of phones don't say which key it was.
    const element = field.current!;
    const before = (event: InputEvent) => {
      const chip = event.inputType === "deleteContentBackward" && !event.isComposing ? chipBefore(textIn(element), chosenIn(sessionId)) : undefined;
      if (!chip || !event.cancelable) return;
      event.preventDefault();
      queueMicrotask(() => typeOver(element, chip.start, chip.end, ""));
    };
    element.addEventListener("beforeinput", before);
    return () => element.removeEventListener("beforeinput", before);
  }, [sessionId]);
  const pick = (item: Item) => {
    const shown = suggestions.get();
    if (!shown) return;
    const { start, end, text, words, one } = choose(textIn(field.current!), shown.trigger, item, chosenIn(sessionId));
    if (one) keepChosen(sessionId, words!, one);
    typeOver(field.current!, start, end, text);
    suggestions.close();
  };

  const works = agent === "working" || agent === "steers";
  const send = (other = false) => {
    const text = field.current!.value.trim();
    const ready = readyToSend(sessionId);
    if (client.isSending(sessionId) || (!text && !attached)) return;
    const aim = aimNow(sessionId);
    const isMeant = text !== "" && aim !== "" && meant.current === aim;
    if (isMeant && !isInstead(aim) && !attached) {
      // From here on, the card has it. It asks about keys, too.
      field.current!.value = "";
      changed();
      return giveOwn(aim, toSend(text, chosenIn(sessionId)).text);
    }
    if ("problem" in ready) return sayAbout(sessionId, ready.problem);
    // The field has only the short name of a file, and a path can hold a key, too.
    checkKeys([toSend(text, chosenIn(sessionId)).text, ...ready.comments.map((one) => one.text)], { session: sessionId }, project, (clean) => sendNow(text, ready, clean, other, isMeant && isInstead(aim) ? aim : ""));
  };
  const sendNow = (text: string, { images, comments, keys }: Ready, clean: (text: string) => string, other: boolean, instead: string) => {
    const { text: whole, ...all } = toSend(text, chosenIn(sessionId));
    // When a key goes out of the text, it doesn't go along in a path or a name.
    const files = all.files.filter((path) => clean(path) === path);
    const named = all.named.filter((one) => clean(one.text) === one.text);
    // The agent may have gone on while the user looked at a warning.
    const agent = agentState(sessionId);
    const works = agent === "working" || agent === "steers";
    const when = agent === "steers" && !other ? "next_step" : "after_turn";
    // It can be over by now, and then the text is only a message. Stopping ends every open approval, so with several of them only this one is refused.
    const isOpen = instead !== "" && aimNow(sessionId) === instead;
    const stops = agent === "working" && (other || (isOpen && client.askCount(sessionId) === 1));
    // The text stays until the server has it, so a refused message is never lost.
    void sendPrompt(sessionId, clean(whole), { images, files, named, comments: comments.map((one) => ({ ...one, text: clean(one.text) })), ...(works ? { when, now: stops } : {}) }, works).then((result) => {
      if (!result.ok) return;
      // The message is there already when the agent hears the no. After a lost connection, the user decides again.
      if (isOpen && !stops && !result.late) refuse(sessionId, instead);
      detach(sessionId, keys);
      const element = field.current?.dataset.session === sessionId ? field.current : undefined;
      const left = withoutSent(element?.value ?? drafts.get(sessionId) ?? "", text);
      const all = chosenIn(sessionId);
      chosen.set(sessionId, new Map(chipsIn(left, all).map(({ path: words }) => [words, all.get(words)!])));
      if (element) {
        element.value = left;
        changed();
      } else drafts.set(sessionId, left);
    });
  };
  /** Up in an empty box, and both keys as long as what came then is as it was. Anything else moves the cursor. */
  const isWalk = ({ key, altKey, metaKey, ctrlKey, shiftKey }: KeyboardEvent): boolean => {
    if ((key !== "ArrowUp" && key !== "ArrowDown") || altKey || metaKey || ctrlKey || shiftKey) return false;
    const { text, start, end } = textIn(field.current!);
    return text === "" ? key === "ArrowUp" : text === brought.current && start === end && end === text.length;
  };
  const walk = (way: "back" | "forward") => {
    const was = field.current!.value;
    if (was === "" && !earlier.asks) earlier.begin();
    void earlier.go(way).then((message) => {
      const element = field.current;
      // The user can have typed on, or can be somewhere else.
      if (!message || element?.dataset.session !== sessionId || element.value !== was || document.activeElement !== element) return;
      const { text, chosen: all } = message === "empty" ? { text: "", chosen: NOTHING } : toField(message, NOTHING);
      chosen.set(sessionId, all);
      typeOver(element, 0, was.length, text);
      brought.current = element.value;
      suggestions.close();
    });
  };
  /** False when the list has nothing to do with this key. */
  const keyInList = (key: string): boolean => {
    const { trigger, items, active } = suggestions.get()!;
    const item = items[active]!;
    // The command is there already, so Enter sends it.
    const isWhole = key === "Enter" && item.kind === "command" && item.command.name === trigger.query;
    if (key === "ArrowDown" || key === "ArrowUp") suggestions.move(key === "ArrowDown" ? 1 : -1);
    else if (key === "Escape" || isWhole) suggestions.close();
    else if (key === "Enter" || key === "Tab") pick(item);
    else return false;
    return !isWhole;
  };
  const keyDown = (event: KeyboardEvent) => {
    // While an input method is composing, the keys belong to it.
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (!event.altKey && !event.metaKey && !event.ctrlKey && !event.shiftKey && suggestions.get() && keyInList(event.key)) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    // A phone's keyboard has none of these, and no Shift+Enter.
    if (entry.phone) return;
    const main = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (main && !event.altKey && !event.shiftKey && event.code === "KeyS") {
      event.preventDefault();
      // The server may have it in a moment, and then it goes out of the box.
      if (!client.isSending(sessionId) && !putAside(sessionId)) bringBack(sessionId);
      return;
    }
    if (isWalk(event)) {
      event.preventDefault();
      return walk(event.key === "ArrowUp" ? "back" : "forward");
    }
    if (event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    send(mac ? event.metaKey : event.ctrlKey);
  };

  const live = agent !== "no";
  const paste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = live ? imagesIn(event.clipboardData) : [];
    if (files.length > 0) {
      event.preventDefault();
      return attach(sessionId, files);
    }
    // Chips come back in the session that they are from. The names in the field may stand for something else by now.
    if (copied?.sessionId !== sessionId || event.clipboardData.getData("text/plain") !== copied.text) return;
    event.preventDefault();
    const { text, chosen: all } = toField(copied.message, chosenIn(sessionId));
    chosen.set(sessionId, all);
    const { start, end } = textIn(event.currentTarget);
    typeOver(event.currentTarget, start, end, text);
  };
  const copy = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const { text, start, end } = textIn(event.currentTarget);
    const part = text.slice(start, end);
    if (!part.includes(GAP)) return;
    event.preventDefault();
    const message = toSend(part, chosenIn(sessionId));
    copied = { sessionId, text: message.text, message };
    event.clipboardData.setData("text/plain", message.text);
    if (event.type === "cut") typeOver(event.currentTarget, start, end, "");
  };
  const drag = (event: DragEvent) => {
    if (!live || !event.dataTransfer.types.includes("Files")) return;
    event.preventDefault();
    setDragged(event.type === "dragover");
    if (event.type === "drop") attach(sessionId, [...event.dataTransfer.files]);
  };
  const full = hasText || attached;
  const words = SEND[agent];
  const instead = hasText && isInstead(aim) && meant.current === aim;
  return (
    <div className="composer" data-dragged={dragged || undefined} onDragOver={drag} onDragLeave={drag} onDrop={drag}>
      {live && <Blind sessionId={sessionId} />}
      <SuggestionList sessionId={sessionId} field={field} store={suggestions} project={project} pick={pick} />
      <div className="composer-field">
        <Chips store={chips} sessionId={sessionId} />
        <textarea
          ref={field} data-testid="composer" aria-label="Message" placeholder={entry.phone ? phoneWords(attached && !isInstead(aim) ? "" : aim, agent, changes) : `${PLACEHOLDER[agent]}. @ files, agents and servers, / commands`} rows={1} spellCheck={entry.phone} onKeyDown={keyDown} onPaste={paste} onCopy={copy} onCut={copy}
          onInput={changed} onSelect={suggest} onBlur={() => suggestions.leave()} onScroll={() => chips.scroll(field.current!.scrollTop)} aria-autocomplete="list"
        />
      </div>
      <div className="composer-bar">
        {live && <AttachButtons draft={sessionId} />}
        <span role="status">{problem || (instead ? <small data-testid="instead">Rejects it, and sends this</small> : connected || entry.phone ? "" : awayWords(server))}</span>
        {!entry.phone && live && <Model sessionId={sessionId} />}
        {(works || agent === "waits") && <Stop key={sessionId} sessionId={sessionId} connected={connected} />}
        {(!works || full) && (
          <button
            type="button" className={`round${full ? " primary" : " secondary nothing"}`} data-testid="send" onClick={() => send()} aria-label={words.now}
            title={words.other && !entry.phone ? `${words.now}: Enter\n${words.other}: ${mac ? "⌘" : "Ctrl+"}Enter` : words.now}
          >
            <Icon name="up" size={18} />
          </button>
        )}
      </div>
    </div>
  );
}

function Blind({ sessionId }: { sessionId: string }) {
  const session = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId));
  const agent = useAgent(session?.agent, sessionId);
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
    <button type="button" className="round stop" data-testid="stop" disabled={!connected || stopping} aria-label={stopping ? "Stopping" : "Stop"} title={stopping ? "Stopping" : "Stop"} onClick={() => setStopping(client.stopTurn(sessionId))}>
      <Icon name="stop" size={20} />
    </button>
  );
}
