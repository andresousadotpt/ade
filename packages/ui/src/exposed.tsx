import type { Exposed as Found } from "@ade/client";
import { useState, useSyncExternalStore } from "react";
import { client, entry } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { seenExposed } from "./kept.ts";
import { list } from "./variables.ts";

/** Files that are named. The changes show the rest. */
const SHOWN = 3;
const words = (text: string) => showHidden(text).text;
const keysOf = ({ files }: Found) => files.flatMap(({ path, names }) => names.map((name) => `${path}\0${name}`));

/** Something is there that the user didn't hide. */
export function isNews(found: Found, seen: Found | undefined): boolean {
  if (!seen) return true;
  const known = new Set(keysOf(seen));
  return found.more > seen.more || keysOf(found).some((key) => !known.has(key));
}

/** A changed file has the value of a secret in it. The value is never shown. */
export function Exposed({ sessionId }: { sessionId: string }) {
  const found = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.exposed ?? null);
  const [, setHidden] = useState<Found>();
  if (!found || !isNews(found, seenExposed.get(sessionId))) return null;
  const { files, more } = found;
  const [first] = files;
  const left = more + Math.max(0, files.length - SHOWN);
  const one = files.length === 1 && more === 0;
  const hide = () => {
    seenExposed.set(sessionId, found);
    setHidden(found);
  };
  return (
    <section className="exposed" role="status" data-testid="exposed">
      <Icon name="alert" />
      <div>
        {one ? <p><span className="code-order exposed-path" title={words(first!.path)}>{words(first!.path)}</span> has the value of {words(list(first!.names))} in it. Take it out before you commit or push.</p> : (
          <>
            <p>{files.length + more} changed files have values of secrets in them. Take them out before you commit or push.</p>
            <ul>
              {files.slice(0, SHOWN).map(({ path, names }) => <li key={path}><span className="code-order exposed-path" title={words(path)}>{words(path)}</span>: {words(list(names))}</li>)}
              {left > 0 && <li>{left} more</li>}
            </ul>
          </>
        )}
      </div>
      {entry.seeChanges && <button type="button" className="secondary" data-testid="exposed-changes" onClick={entry.seeChanges}>See changes</button>}
      <button type="button" className="quiet-button" data-testid="exposed-hide" onClick={hide}>Hide</button>
    </section>
  );
}
