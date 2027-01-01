import type { Server } from "@ade/client";
import { useEffect, useRef, type ReactNode } from "react";
import { keyWords, serverName } from "./server-words.ts";
import { ValueField, type Field } from "./value-field.tsx";
import { list } from "./variables.ts";

const plainName = (server: Server) => serverName(server).replace(/\s+/g, " ").trim().toLowerCase();
/** Letters of other alphabets can look the same. */
const isOdd = (server: Server) => /[^\x20-\x7e]/.test(serverName(server));

export type Tick = { server: Server; /** Why it can't be chosen. */ off?: string; about?: string; warning?: boolean };

/** The fields for servers with a value of their own. What is typed is only in them. */
export type OwnValues = Map<string, Field>;
function OwnValue({ server, secret, off, values, enter }: { server: Server; secret: boolean; off: boolean; values: OwnValues; enter: () => void }) {
  const field = useRef<Field>(null);
  useEffect(() => {
    field.current!.focus();
    return () => void values.delete(server.key);
  }, [server.key, values]);
  // The field changes into a larger one for a value with several lines.
  useEffect(() => void values.set(server.key, field.current!));
  return <ValueField field={field} secret={secret} testId="variable-own-value" off={off} enter={enter} />;
}

/** Which servers, with a tick for each. */
export function ServerTicks({ ticks, chosen, change, busy, own, children }: {
  ticks: Tick[];
  chosen: ReadonlySet<string>;
  change: (chosen: Set<string>) => void;
  busy: boolean;
  /** For a value of its own on one server. */
  own?: { keys: ReadonlySet<string>; change: (keys: Set<string>) => void; values: OwnValues; secret: boolean; enter: () => void };
  children?: ReactNode;
}) {
  const turn = (keys: ReadonlySet<string>, key: string) => {
    const next = new Set(keys);
    if (!next.delete(key)) next.add(key);
    return next;
  };
  const several = ticks.filter(({ server, off }) => !off && chosen.has(server.key)).length > 1;
  return (
    <div>
      <ul className="import-rows server-ticks">
        {ticks.map(({ server, off, about, warning }) => {
          // Any computer of the group can take the name of another one.
          const twin = server.id !== undefined && (isOdd(server) || ticks.some((other) => other.server.key !== server.key && (isOdd(other.server) || plainName(other.server) === plainName(server))));
          const { key } = server;
          const ticked = !off && chosen.has(key);
          const hasOwn = ticked && own?.keys.has(key) === true;
          return (
            <li key={key} data-testid="variable-on" data-name={server.name}>
              <label>
                <input type="checkbox" checked={ticked} disabled={off !== undefined || busy} onChange={() => change(turn(chosen, key))} />
                <span><span className="tick-name">{serverName(server)}{twin && <span className="tick-key"> {keyWords(server.id!)}</span>}</span>{(off ?? about) && <small className={warning ? "warning" : undefined}>{off ?? about}</small>}</span>
              </label>
              {own && ticked && (several || hasOwn) && (
                <button type="button" className="quiet-button" data-testid="variable-own" disabled={busy} onClick={() => own.change(turn(own.keys, key))}>{hasOwn ? "The same value" : "Another value"}</button>
              )}
              {hasOwn && <OwnValue server={server} secret={own.secret} off={busy} values={own.values} enter={own.enter} />}
            </li>
          );
        })}
      </ul>
      {children}
    </div>
  );
}

/** "2 servers can open this. mac-mini keeps a locked copy without the name." */
export function openWords(count: number, others: Server[]): string {
  const can = count === 0 ? "Choose at least one server." : `${count} ${count === 1 ? "server" : "servers"} can open this.`;
  return others.length === 0 ? can : `${can} ${list(others.map(serverName))} ${others.length === 1 ? "keeps" : "keep"} a locked copy without the name.`;
}
