import type { Row } from "@ade/client";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { client } from "./core.ts";
import { Icon } from "./icons.tsx";
import { outputs, turnedThoughts } from "./kept.ts";
import { Markdown } from "./markdown.tsx";
import { thoughts, thoughtWords } from "./thoughts.ts";
import { shorten } from "./tool-output.ts";

/** How often an open line asks for more while the agent thinks. */
const AGAIN = 1_000;

/** What the agent thinks, as one line. The text comes only when it is open. docs/chat.md is the contract. */
export function ThoughtLine({ sessionId, row }: { sessionId: string; row: Extract<Row, { type: "tool" }> }) {
  const key = `${sessionId}:${row.id}`;
  const how = useSyncExternalStore(thoughts.subscribe, thoughts.get);
  const [turned, setTurned] = useState(() => turnedThoughts.has(`${how} ${key}`));
  const open = turned !== (how === "open");
  const runs = row.state === "running";
  const words = thoughtWords(runs, row.ms);
  // Its text was lost with the server.
  if (!runs && row.outputBytes === 0) return <div className="tool-line thought" data-testid="thought"><Icon name="think" /><span className="verb">{words}</span></div>;
  const toggle = () => {
    if (turned) turnedThoughts.delete(`${how} ${key}`);
    else turnedThoughts.add(`${how} ${key}`);
    if (open) outputs.delete(key);
    setTurned(!turned);
  };
  return (
    <>
      <button type="button" className="tool-line thought" data-testid="thought" aria-expanded={open} onClick={toggle}><Icon name="think" /><span className="verb">{words}</span><Icon name={open ? "down" : "right"} size={14} /></button>
      {open && <ThoughtText key={key} sessionId={sessionId} rowId={row.id} runs={runs} />}
    </>
  );
}

function ThoughtText({ sessionId, rowId, runs }: { sessionId: string; rowId: string; runs: boolean }) {
  const key = `${sessionId}:${rowId}`;
  const [text, setText] = useState(() => outputs.get(key));
  const [failed, setFailed] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const follows = useRef(true);
  useEffect(() => {
    if (!runs && outputs.has(key)) return;
    let here = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = () => client.output(sessionId, rowId).then((whole) => {
      if (!here) return;
      const shown = shorten(whole);
      setText(shown);
      if (runs) timer = setTimeout(ask, AGAIN);
      else outputs.set(key, shown);
    }, () => {
      if (!here) return;
      if (runs) timer = setTimeout(ask, AGAIN);
      else setFailed(true);
    });
    void ask();
    return () => {
      here = false;
      clearTimeout(timer);
    };
  }, [runs, key]);
  useLayoutEffect(() => {
    if (runs && follows.current) box.current!.scrollTop = box.current!.scrollHeight;
  }, [text, runs]);
  const scrolled = ({ currentTarget: { scrollTop, scrollHeight, clientHeight } }: { currentTarget: HTMLElement }) => void (follows.current = scrollHeight - scrollTop - clientHeight < 24);
  return (
    <div ref={box} className="output summary thought-text" data-testid="thought-text" role="region" aria-label="What the agent thinks" tabIndex={0} onScroll={scrolled}>
      {text !== undefined ? <Markdown text={text} /> : <p>{failed ? "The text could not be loaded" : "Loading the text"}</p>}
    </div>
  );
}
